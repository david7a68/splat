//! The note reader: the title line and its
//! actions, the Log field, the file line, the note's faults with their repairs, the value rows
//! with Change and their pickers, the note's text, what other notes say about it, and the pane's
//! footer. Every act is the reader's own (`world::model`).
mod relationships;
mod sections;
pub(in crate::gui::pages) mod visits;

use super::{SplatRoot, act, footer, on_key, on_words};
use crate::gui::{icons, kit, theme};
use crate::lookup::card::Destination;
use crate::lookup::{ContentIndex, Item};
use crate::persistence::Campaign;
use crate::world::model::{BodyFacts, JoinAct, PickAct, TitleAct, ValueShown, missing_text};
use crate::world::page::{Connection, ConnectionPages};
use crate::world::texts::Place;
use crate::world::{InlineField, Nav, is_link_list};
use gpui::{
    AnyElement, Context, Hsla, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};
use splat_content::matching::choices::{ChoiceList, Found};
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
use std::sync::Arc;
use uuid::Uuid;

/// The label column of a value row.
const LABEL_COLUMN: f32 = 104.0;

/// The widest value column.
pub(super) const VALUE_COLUMN: gpui::Pixels = px(240.0);

/// A handler that acts on the note `id` with the host's reader, its item, the notes and the
/// campaign; the `Nav` an act returns goes to the host.
fn on_item<E: ?Sized + 'static>(
    cx: &mut Context<SplatRoot>,
    host: Host,
    id: Uuid,
    f: impl Fn(&mut crate::world::Reader, &Item, &ContentIndex, &Campaign) -> Option<Nav> + 'static,
) -> super::Handler<E> {
    act(cx, move |root, campaign, index, _, _| {
        let Some(at) = index.position(id) else {
            return;
        };
        let nav = f(host.reader(root), &index.items[at], index, campaign);
        if let Some(nav) = nav {
            host.take_nav(root, nav, index);
        }
    })
}

/// Open the note `to`. A press carries the note's identity, not its place in the index: a
/// reload between the draw and the press moves places, and the note may be gone.
fn go(
    to: Uuid,
) -> impl Fn(&mut crate::world::Reader, &Item, &ContentIndex, &Campaign) -> Option<Nav> {
    move |reader, _, index, _| reader.go_to(index.position(to)?)
}

/// Keep the specific occurrence, including for a Session in a read-only pane.
fn go_excerpt(
    to: Uuid,
    origin: crate::world::lines::SourceLine,
) -> impl Fn(&mut crate::world::Reader, &Item, &ContentIndex, &Campaign) -> Option<Nav> {
    move |reader, _, index, _| {
        let source = index.position(to)?;
        reader.show_passage(Some(to), Some(crate::world::Passage::Excerpt(origin, None)));
        Some(Nav::Item(source))
    }
}

/// The open note's pane: the reader as the pane's body, its messages in the footer.
pub(super) fn render(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = &index.items[at];
    let reader = &mut root.app.world_page.reader;
    reader.open_item(item);
    reader.check_disk(index, Some(campaign));
    let app = &mut root.app;
    let history = kit::messages::Footer::new("world-footer", window, cx);
    let lines = app.world_page.footer_plain(
        &history.frame,
        Some((
            item,
            app.encounters.run().and_then(|run| run.save_problem()),
        )),
        index,
        campaign,
        |frame, messages| {
            root.pages
                .world
                .threads
                .messages(campaign.id, item.entry.id, frame, messages);
            app.sessions
                .thread_messages(index, item.entry.id, frame, messages);
            crate::world::TrackerUi::history_footer(
                &crate::trackers::Reader(&mut app.trackers),
                item.entry.id,
                frame,
                messages,
            );
        },
    );
    root.pages.world.jump.campaign = Some(campaign.id);
    root.pages.world.jump.passage = app.world_page.passage();
    let scroll = root.pages.world.jump.scroll(item.entry.id);
    let footer = kit::messages::lines_in(
        history,
        &super::detail_scope(),
        Host::World.receipts(root, lines),
        root.pages
            .world
            .jump
            .footer_room(scroll.bounds().size.width),
        window,
        cx,
        kit::messages::handler(cx, footer::pressed),
    );
    let body = render_reader(root, Host::World, (item, at), index, campaign, window, cx);
    let find = root.pages.world.jump.find.clone();
    let pane = kit::Pane::form(
        ("world-reader", item.entry.id.as_u128() as u64),
        &super::detail_scope(),
    )
    .scroll(&scroll)
    .find(&find, "Find in note")
    .messages(footer)
    .child(body);
    session_header(pane, root, Host::World, item, cx)
        .note_column()
        .into_any_element()
}

/// Whose note reader a view draws (one `world::Reader` each): the World page's, or
/// Lookup's compact one beside any page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Host {
    World,
    Lookup,
}

impl Host {
    /// An element id of this host's reader: World's as given, Lookup's with `lookup-` before
    /// its name. Both readers can be open at once, on the same note: a part that keeps state
    /// by its own id (a Markdown roll table, a layer's anchor) or that the harness finds by it
    /// must not be the other reader's (`both_readers::no_id_is_in_both_readers`).
    pub(crate) fn id(self, id: impl Into<gpui::ElementId>) -> gpui::ElementId {
        use gpui::ElementId;
        let id = id.into();
        match (self, id) {
            (Host::World, id) => id,
            (Host::Lookup, ElementId::Name(name)) => {
                ElementId::Name(format!("lookup-{name}").into())
            }
            (Host::Lookup, ElementId::NamedInteger(name, n)) => {
                ElementId::NamedInteger(format!("lookup-{name}").into(), n)
            }
            (Host::Lookup, id) => ElementId::NamedChild(std::sync::Arc::new(id), "lookup".into()),
        }
    }

    /// The host's reader.
    pub(crate) fn reader(self, root: &mut SplatRoot) -> &mut crate::world::Reader {
        match self {
            Host::World => &mut root.app.world_page.reader,
            Host::Lookup => &mut root.app.lookup.reader,
        }
    }

    /// Go where a reader's act or link leads: World's page opens the note (or asks Lookup for a
    /// missing one), Lookup shows it.
    pub(crate) fn take_nav(self, root: &mut SplatRoot, nav: Nav, index: &ContentIndex) {
        match self {
            Host::World => {
                // Adding a member changes the NPC but leaves the guild open.
                // Keep the picker’s focus when this is already the destination.
                let follow = matches!(nav, Nav::Item(_))
                    || matches!(nav, Nav::Return { show, .. } if root.app.world_page.selected() != Some(show));
                root.app.world_page.take_nav(nav, index);
                if follow {
                    root.pages.world.jump.resume_text = root.app.world_page.selected();
                }
            }
            Host::Lookup => root.app.lookup.follow_nav(nav),
        }
    }

    /// The place of the host's editor of a world entry's text (`world::texts::Place`).
    pub(crate) fn place(self) -> Place {
        match self {
            Host::World => Place::World,
            Host::Lookup => Place::Lookup,
        }
    }

    /// An inline field can be open on both surfaces. Only the field that has
    /// the keyboard claims Ctrl+S, including when a button in it has focus.
    fn inline_context(self) -> &'static str {
        match self {
            Host::World => "WorldStatus",
            Host::Lookup => "LookupStatus",
        }
    }

    fn focused_field(self, window: &Window) -> Option<InlineField> {
        window.context_stack().iter().find_map(|context| {
            context
                .get(self.inline_context())
                .and_then(|key| InlineField::of_key(key))
        })
    }

    fn inline_focused(self, window: &Window) -> bool {
        self.focused_field(window).is_some()
    }

    /// The host's scroll and its heading jump.
    pub(crate) fn jump(self, root: &mut SplatRoot) -> &mut Jump {
        match self {
            Host::World => &mut root.pages.world.jump,
            Host::Lookup => &mut root.pages.lookup.jump,
        }
    }
}

/// A reader's scroll columns and the heading a link asked it to show (`asked`).
#[derive(Default)]
pub(crate) struct Jump {
    reveal_initiative: Option<Uuid>,
    /// A follow or history step gives this note the keyboard when the reader draws it.
    pub(crate) resume_text: Option<Uuid>,
    log_origin: kit::pane_step::Detour<(Uuid, Uuid)>,
    inline_origin: kit::pane_step::Detour<(Uuid, Uuid)>,
    pub(super) copied: Option<kit::Copied<super::footer::CopyOwner>>,
    undo_widths: kit::messages::UndoWidths,
    /// The reader's own snapshot, open only for the conflict that requested it.
    comparison: kit::comparison::Review,
    connections: Option<Connections>,
    connection_size: usize,
    campaign: Option<Uuid>,
    /// A campaign may share a note ID with another campaign. Each pane keeps
    /// its own places, including each passage visited within the same note.
    visits: Vec<(Reading, Visit)>,
    /// Each reader can revisit different passages within one note.
    pub(super) passage: u64,
    destination: DestinationState,
    /// This reader's typed jump to a heading: its own, so another reader of the same note never
    /// takes it. It ends as `kit::markdown::jump` says, or when the reader no longer shows that
    /// note (`pages::end_heading_asks`).
    pub(crate) asked: kit::markdown::PaneJump<Uuid>,
    /// This reader's find in the note it shows (`kit::find`): the pane's bar and the note's
    /// documents share it.
    pub(crate) find: kit::FindHandle,
    /// The reader's Log, text and draft review controls, each with its own focus handle.
    fields: Vec<(Field, gpui::FocusHandle)>,
    /// Keep the caret when following a link back from another note. Only the
    /// current editor (last) can own the reader's keys. History belongs to the draft.
    editors: visits::Visits<(Uuid, Uuid, u64)>,
}

type Reading = (Option<Uuid>, Uuid, u64);

#[derive(Default)]
enum DestinationState {
    #[default]
    Idle,
    Asked(Reading, crate::world::Passage),
    Drawing(Reading, BodyRevision, String),
    Missing(Reading, BodyRevision, String),
}

/// Controls whose focus the reader checks when routing Escape or Save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Log,
    Review,
    /// The world entry's text (its `NoteEditor`).
    Text,
}

/// The last item is the one on screen. A quiet frame leaves it in place.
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
    if items.last().is_some_and(|(k, _)| *k == key) {
        return &mut items.last_mut().expect("current visit").1;
    }
    let value = match items.iter().position(|(k, _)| *k == key) {
        Some(at) => items.remove(at).1,
        None => {
            if items.len() == limit {
                items.remove(0);
            }
            new()
        }
    };
    items.push((key, value));
    &mut items.last_mut().expect("inserted visit").1
}

/// The scroll position, expanded excerpts and original session jump have
/// the same lifetime. Each reader visit owns exactly one set.
#[derive(Default)]
struct Visit {
    scroll: gpui::ScrollHandle,
    groups: std::collections::HashMap<(bool, String), bool>,
    excerpts: std::collections::HashMap<(bool, Uuid), usize>,
    target: Option<crate::world::Passage>,
}

impl Jump {
    fn visit(&mut self, id: Uuid) -> &mut Visit {
        recent_mut(
            &mut self.visits,
            (self.campaign, id, self.passage),
            crate::places::KEPT + 1,
            Default::default,
        )
    }

    /// Both readers keep the full name on a narrow Undo's hint and key path.
    pub(crate) fn footer_room(&mut self, width: gpui::Pixels) -> kit::messages::Room<'_> {
        self.undo_widths.frame();
        kit::messages::Room {
            width: kit::panes::footer_width(width),
            widths: &mut self.undo_widths,
        }
    }

    /// The scroll column of note `id`, made at its top when the note has none.
    pub(crate) fn scroll(&mut self, id: Uuid) -> gpui::ScrollHandle {
        self.visit(id).scroll.clone()
    }

    /// The focus handle of `field`'s box, made once.
    pub(super) fn field(&mut self, field: Field, cx: &mut gpui::App) -> gpui::FocusHandle {
        if let Some((_, handle)) = self.fields.iter().find(|(kept, _)| *kept == field) {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        self.fields.push((field, handle.clone()));
        handle
    }

    /// Access the reader's actual editor. A check must not create one.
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

    /// The campaign and note whose text editor has the keyboard, if one does.
    pub(crate) fn writing(&self, window: &Window, cx: &gpui::App) -> Option<(Uuid, Uuid)> {
        self.editors
            .current()
            .filter(|(_, handle)| handle.focused(window, cx))
            .map(|(&(campaign, id, _), _)| (campaign, id))
    }

    /// Whether one of `fields` had the keyboard in the last frame drawn.
    fn focused(&self, fields: &[Field], window: &Window, cx: &gpui::App) -> bool {
        self.fields
            .iter()
            .any(|(field, handle)| fields.contains(field) && handle.contains_focused(window, cx))
    }
}

/// Ctrl+S is local to the visible reader. A clean or blocked field still takes the key.
fn field_save_key(root: &mut SplatRoot, host: Host, window: &Window, cx: &gpui::App) -> bool {
    let status = host.focused_field(window);
    let review = host.jump(root).focused(&[Field::Review], window, cx);
    if status.is_none() && !review {
        return false;
    }
    let Some((campaign, index)) = super::world(root) else {
        return true;
    };
    let at = match host {
        Host::World => match root.app.world_page.pane(&index) {
            crate::world::page::Pane::Note(at) => at,
            _ => return true,
        },
        Host::Lookup => match root.app.lookup.showing() {
            crate::lookup::panel_view::Showing::Entry(at) => at,
            _ => return true,
        },
    };
    let Some(item) = index.items.get(at) else {
        return true;
    };
    let reader = host.reader(root);
    let nav = if let Some(field) = status {
        reader.save_field(field, item, &index, &campaign)
    } else if reader.draft_can_save(item.entry.id, &campaign) {
        reader.save_draft(item, &index, &campaign)
    } else {
        None
    };
    if let Some(nav) = nav {
        host.take_nav(root, nav, &index);
    }
    true
}

pub(crate) fn lookup_save_key(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    if !root.app.lookup.drawn() {
        return false;
    }
    if root.app.lookup.generated_on_screen()
        && super::super::lookup::panel::generated_focused(window)
    {
        root.app
            .lookup
            .save_generated(&mut root.app.world_page.creations);
        return true;
    }
    field_save_key(root, Host::Lookup, window, cx)
}

/// Save only the reader whose editor has the keyboard, before the rest of the page.
pub(crate) fn text_save_key(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    for host in [Host::Lookup, Host::World] {
        let visible = match host {
            Host::Lookup => root.app.lookup.drawn(),
            Host::World => root.app.page == crate::Page::World,
        };
        if visible && let Some((campaign, id)) = host.jump(root).writing(window, cx) {
            root.app.world_notes.texts().save_now(campaign, id);
            return true;
        }
    }
    root.app.page == crate::Page::World && field_save_key(root, Host::World, window, cx)
}

/// A followed link's heading in the note `id`, as `host`'s reader keeps it: its jump asks for
/// it once, and the text scrolls to it once its place is known. Every reader of a host's note
/// calls this, with a campaign open or not.
pub(crate) fn ask_link_heading(root: &mut SplatRoot, host: Host, id: Uuid) {
    if host == Host::Lookup {
        root.pages.lookup.jump.campaign = root.app.campaigns.active_id();
        root.pages.lookup.jump.passage = root.app.lookup.passage();
    }
    if let Some(target) = host.reader(root).take_passage_for(id) {
        let jump = host.jump(root);
        let scroll = jump.scroll(id);
        jump.asked
            .ask(id, id, target.heading().map(str::to_owned), &scroll);
        let visit = (jump.campaign, id, jump.passage);
        jump.visit(id).target = Some(target.clone());
        jump.destination = DestinationState::Asked(visit, target);
    }
}

/// The choice a link to several notes waits for (`world::Reader::choose_link`): its words and
/// one link to each note. Lookup draws it with no entry open too.
pub(crate) fn link_choices(
    root: &mut SplatRoot,
    host: Host,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let reader = host.reader(root);
    reader.refresh_choice(index);
    if reader.link_choices().is_empty() {
        return None;
    }
    let c = theme::colors();
    let mut column = kit::v_flex().children(
        reader
            .link_words()
            .map(|words| kit::text(theme::Type::Strong, c.text, words.to_owned())),
    );
    column = column.child(kit::text(
        theme::Type::Small,
        c.muted,
        format!("{} Choose one.", crate::lookup::card::LINK_MANY),
    ));
    for &position in reader.link_choices() {
        let item = &index.items[position];
        let generation = index.generation();
        let label = if item.owner.is_empty() || item.is_world_note() {
            item.entry.path.clone()
        } else {
            format!("{} · {}", item.owner, item.entry.path)
        };
        column = column.child(
            kit::Link::object(
                host.id(("world-many", position)),
                label,
                Some(index.result_destination(position)),
            )
            .wrap()
            .on_click(kit::clicked(cx, move |root| {
                // Reading a package does not require a writable campaign.
                if let Some(index) = root.app.lookup.index()
                    && index.generation() == generation
                    && let Some(nav) = host.reader(root).choose_many(&index, position)
                {
                    host.take_nav(root, nav, &index);
                }
            })),
        );
    }
    Some(
        column
            .child(kit::button::flush_line([kit::Button::quiet(
                host.id("world-many-cancel"),
                "Cancel",
            )
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                host.reader(root).drop_choice()
            }))]))
            .into_any_element(),
    )
}

/// Keep the route to the editable session visible at any excerpt, including
/// the end of a long note. Recheck the session and the passage at the press.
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
    let id = item.entry.id;
    let target = host.jump(root).visit(id).target.clone();
    let path = item.entry.path.clone();
    pane.header(kit::button::line([kit::Button::quiet(
        host.id("world-open-session"),
        "Open this session",
    )
    .on_click(act(cx, move |root, campaign, index, _, _| {
        let Some(at) = index.position(id) else { return };
        let item = &index.items[at];
        let sessions = &mut root.app.sessions;
        let Some(note) = sessions
            .gv_notes()
            .iter()
            .find(|note| crate::world::indexed_path(&campaign.path, &note.path) == path)
        else {
            host.reader(root)
                .text_refused("This session is missing. Check its file.".into());
            return;
        };
        let session = note.id;
        if item.entry.path != path
            || sessions
                .gv_notes()
                .iter()
                .filter(|note| note.id == session)
                .count()
                != 1
        {
            host.reader(root)
                .text_refused("Check the copies of this session first.".into());
            return;
        }
        sessions.open(session);
        if let Some(target) = &target {
            let Some(snapshot) = sessions.gv_note_snapshot() else {
                host.reader(root).text_refused(target.missing());
                return;
            };
            let start = match target {
                crate::world::Passage::Excerpt(source, _) => {
                    source.session_start(&snapshot.words, &item.entry.name)
                }
                _ => target.range(&snapshot).map(|r| r.start),
            };
            let Some(at) = start else {
                host.reader(root).text_refused(target.missing());
                return;
            };
            sessions.gv_show_in_note(at);
        }
        root.app.lookup.close();
        root.app.page = crate::Page::Sessions;
    }))]))
}

/// The reader's body for the note `item`, in `host`'s reader.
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
    super::super::trackers::history::reader_shows(root, host, id);
    ask_link_heading(root, host, id);
    let jump = host.jump(root);
    jump.connection_size = Connections::size(window.viewport_size().height);
    let scroll = jump.scroll(id);
    let landing = jump.asked.landing().clone();
    let find = jump.find.clone();
    let log_focused = jump.focused(&[Field::Log], window, cx);
    let inline_focused = host.inline_focused(window);
    let text_focused = jump.focused(&[Field::Text], window, cx);
    let mut facts = host.reader(root).body_facts(item, index, Some(campaign));
    // Keep the path and repair links on screen when they identify a problem.
    // A clean typed note only needs them in its actions.
    let file = facts.file_line.take_if(|line| {
        !facts.plain_note
            && !line.shared_name
            && line.editor
            && facts.notices.is_empty()
            && facts.warnings.is_empty()
            && facts.unread.is_none()
            && facts.duplicates.is_empty()
            && facts.rename.is_none()
            && crate::world::files::Note::of(index, id).is_some()
    });
    let mut column = kit::v_flex().w_full().pb(theme::L).when(
        host == Host::World
            && root.pages.world.separate_connections
            && !host
                .jump(root)
                .connections
                .as_ref()
                .is_some_and(|view| view.wide),
        |column| column.max_w(theme::READER_MEASURE).ml_auto(),
    );
    // A link to several notes waits for the DM's choice, above the text.
    column = column.children(link_choices(root, host, index, cx));
    column = column
        .relative()
        .child(kit::markdown::select::entry(
            host.id(("world-entry", id.as_u128() as u64)),
            Some(crate::lookup::NoteFile::of(&item.entry)),
        ))
        .child(title_line(root, host, item, index, campaign, file, cx));
    let log = log_field(root, host, item, index, campaign, cx);
    let editing = host.reader(root).editing(id, campaign);
    // While a field of the reader has the keyboard, Escape is the field's, not Lookup's. A
    // field that this frame does not draw holds nothing, wherever the focus was left.
    // A world entry the DM can edit: its text is written where it is read.
    let writable = crate::world::edit::editable_text(item, index);
    let inline_open = host.reader(root).has_open_fields();
    let status_active = inline_open && inline_focused;
    let page = root.focus.clone();
    let jump = host.jump(root);
    jump.log_origin
        .show((campaign.id, id), log.is_some(), &page, window, cx);
    jump.inline_origin
        .show((campaign.id, id), inline_open, &page, window, cx);
    host.reader(root).set_fields_focused(
        (log.is_some() && log_focused) || status_active || (writable && text_focused),
    );
    if let Some(log) = log {
        column = column.child(log);
    }
    if !editing
        && !crate::world::stories::is_story(item)
        && let Some(shared) = root.app.lookup.index()
        && shared.generation() == index.generation()
        && !index.duplicate_world.contains_key(&item.entry.path)
    {
        column = column.children(super::stories::for_note(&shared, at, host, cx));
    }
    // Empty value blocks add no blank band in either reader.
    let mut empty_value_block = false;
    if editing {
        column = column.child(super::panes::review_draft(
            root, host, item, index, campaign, cx,
        ));
        // Leave the other fields open below the review in their usual order.
        let fields: Vec<_> = host.reader(root).open_fields().collect();
        for field in fields {
            column = column.child(inline_field(root, host, item, field, true, window, cx));
        }
    } else {
        column = column.child(faults(&facts, host, item, campaign, cx));
        if facts.values {
            empty_value_block = host.reader(root).value_rows(item, index).is_empty()
                && !host.reader(root).has_open_fields()
                && !crate::world::fights(&item.entry);
            if !empty_value_block {
                column = column.child(values(root, host, item, index, campaign, window, cx));
            }
        }
    }
    if facts.duplicate_values {
        column = column.child(duplicate_values(host, item, index, window, cx));
    }
    if (item.entry.kind == "world" || item.is_world_note()) && !facts.has_prose && !writable {
        column = column.child(
            div()
                .pt(theme::L)
                .child(kit::secondary_text("Nothing written yet.")),
        );
        empty_value_block = false;
    }
    // The note by its place in the shared index this frame reads (one load: one generation).
    let shared = root
        .app
        .lookup
        .index()
        .filter(|shared| shared.generation() == index.generation())
        .map(|shared| (shared, at));
    let inline = host != Host::World
        || (!root.pages.world.separate_connections && !root.pages.world.hide_connections);
    let text = writable.then(|| {
        let can_log = host.reader(root).can_log(item, index, campaign);
        text_editor(
            root,
            host,
            (item, can_log),
            campaign,
            (&scroll, &landing, &find),
            window,
            cx,
        )
    });
    if host == Host::World && (item.entry.kind == "world" || item.is_world_note()) {
        column = column.children(note_questions(
            &root.app.world_page,
            index,
            at,
            &mut root.pages.world.focus_answer,
            cx,
        ));
    }
    if crate::world::stories::empty_sections(item) {
        column = column.child(kit::help(crate::world::stories::SECTION_HELP));
    }
    if facts.plain_note {
        column = column.children(properties(host, item));
        column =
            column.children(shared.map(|shown| note_text(root, host, shown, text, &scroll, cx)));
        column = column.when(inline, |col| {
            col.child(related(root, host, item, index, cx))
        });
    } else {
        let history = super::super::trackers::history::render(root, host, &item.entry, window, cx);
        let related = kit::v_flex().children(history).when(inline, |col| {
            col.child(related(root, host, item, index, cx))
        });
        let fault = host.reader(root).fault_entry(item);
        let links = match root.app.lookup.index() {
            Some(index) => crate::gui::pages::reader::entry::index_links(index),
            None => std::rc::Rc::new(crate::library::view::NoLinks),
        };
        column = column.children(shared.map(|shown| {
            entry_text(
                host,
                shown,
                fault,
                links,
                (empty_value_block, text),
                related,
                (&scroll, &landing, &find),
                cx,
            )
        }));
    }
    if facts.make_type {
        column = column.child(make_type(root, host, item, cx));
    }
    column
        .child(kit::markdown::select::end())
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
/// An entry's text as the reader shows every entry: its stat
/// block or facts, its sections, then the tracker history of a house rule note in play and what
/// other notes say about it, then the closed end sections. Its related, feature and spell links
/// open their notes here; a note link in its words follows from this note; a dice number rolls.
fn entry_text(
    host: Host,
    (index, at): (std::sync::Arc<ContentIndex>, usize),
    fault: Option<std::sync::Arc<crate::design::memo::Revised<splat::content::Entry>>>,
    links: std::rc::Rc<dyn crate::library::view::Links>,
    (empty_value_block, text): (bool, Option<AnyElement>),
    related: impl IntoElement,
    (scroll, landing, find): (
        &gpui::ScrollHandle,
        &kit::markdown::Landing,
        &kit::FindHandle,
    ),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = &index.items[at];
    let id = item.entry.id;
    // The words come from the index's item, and from the file's own parse when the reader
    // reads that (`fault_entry`): the text is made again when either is new.
    let words = (
        fault
            .as_ref()
            .map_or(item.revision(), |fault| fault.revision()),
        item.revision(),
    );
    // The entry by its id, at its place in the notes at the press.
    let go = kit::on_edit(
        cx,
        move |root, to: &crate::gui::pages::reader::entry::EntryLink| {
            if let Some((_, index)) = super::world(root)
                && let Some(to) = to.place_in(&index)
            {
                let reader = host.reader(root);
                if let Some(nav) = reader.go_to(to) {
                    host.take_nav(root, nav, &index);
                }
            }
        },
    );
    let follow = follow_destination(host, cx);
    let view_id = host.id(("world-entry", id.as_u128() as u64));
    crate::gui::pages::reader::entry::EntryView::new(
        view_id,
        words,
        move || {
            let item = &index.items[at];
            // The item's reading is the one its title line reads.
            let (entry, reading) = match fault.as_deref() {
                None => (&item.entry, item.reading().cloned()),
                Some(fault) => (&**fault, fault.reading().ok().flatten()),
            };
            crate::gui::pages::reader::entry::EntryText::read(
                &item.entry.name,
                Some(entry),
                reading,
                &item.entry.body,
                crate::gui::pages::reader::entry::Source::of_item(&index, at),
            )
        },
        links,
    )
    .empty_value_block(empty_value_block)
    .when_some(text, |view, text| match host {
        Host::World => view.editor(text),
        Host::Lookup => view.text(text),
    })
    .related(related)
    .on_open(move |link, window, cx| go(link, window, cx))
    .on_note(follow)
    .jump_in(scroll)
    .lands(landing)
    .find(find)
    .into_any_element()
}

/// Resolve each link from the note it belongs to, including links inside embeds.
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

/// World, Lookup and section tiles return the same draft's snapshot after each edit or step.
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

/// A first line for the summary above the built-in headings. Opening a
/// fresh note, in the reader or on a card, writes nothing until typing.
pub(crate) const SUMMARY_LINE: splat_content_ui::note_editor::FreshLine =
    splat_content_ui::note_editor::FreshLine {
        at: 0,
        before: "",
        then: "\n\n",
    };

/// An unfinished answer owns its source checkbox in every reader.
pub(crate) fn resume_task(
    id: Uuid,
    cx: &Context<SplatRoot>,
) -> impl Fn(&str, usize, &mut gpui::App) -> bool + use<> {
    let root = cx.weak_entity();
    move |body, at, cx| {
        root.update(cx, |root, cx| {
            let Some(index) = root.app.lookup.index() else {
                return false;
            };
            let inline = root.app.page == crate::Page::World
                && !root.app.lookup.open
                && !root.pages.world.hide_connections;
            if !root
                .app
                .world_page
                .resume_task(&index, id, body, at, inline)
            {
                return false;
            }
            root.app.lookup.close();
            root.app.page = crate::Page::World;
            root.pages.world.focus_answer = true;
            cx.notify();
            true
        })
        .unwrap_or(true)
    }
}

/// Keep the same editor and input handle when a file conflict pauses saving.
fn text_editor(
    root: &mut SplatRoot,
    host: Host,
    (item, can_log): (&Item, bool),
    campaign: &Campaign,
    (scroll, landing, find): (
        &gpui::ScrollHandle,
        &kit::markdown::Landing,
        &kit::FindHandle,
    ),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use crate::world::texts::TextState;
    let id = item.entry.id;
    let campaign_id = campaign.id;
    let place = host.place();
    let texts = root.app.world_notes.texts().clone();
    let view = match texts.view(campaign, item, place) {
        Ok(view) => view,
        Err(error) => {
            return kit::Message::new(kit::Tone::Error, error)
                .small()
                .into_any_element();
        }
    };
    let jump = host.jump(root);
    let handle = jump
        .editors
        .open((campaign_id, id, jump.passage), &view.snapshot, window, cx);
    let resume = jump.resume_text.take() == Some(id);
    let new_note = host.reader(root).take_text_focus(id);
    if new_note || resume {
        handle.follow(&view.snapshot, window, cx);
        // Inline creation leaves the source editor active. On the first follow,
        // offer the same summary line as New. A saved caret takes precedence.
        let first_follow = resume && handle.at_rest(cx) && {
            let kind = crate::world::world_type(&item.entry);
            kind.has_starter_sections(&view.words)
                && root
                    .app
                    .lookup
                    .index()
                    .is_some_and(|index| !crate::world::uses_template(&index, &kind))
        };
        handle.focus(window, cx);
        if (new_note || first_follow) && view.words.starts_with("## ") {
            handle.open_line(SUMMARY_LINE, window, cx);
        }
    }
    let jump = host.jump(root);
    let here = (Some(campaign_id), id, jump.passage);
    let target_notice = match std::mem::take(&mut jump.destination) {
        DestinationState::Asked(owner, target) if owner == here => {
            if let Some(bytes) = target.range(&view.snapshot) {
                handle.follow(&view.snapshot, window, cx);
                if target.heading().is_some() && view.snapshot.headings().holds(bytes.start) {
                    // Leave the heading drawn for the reader's jump. A link
                    // followed while writing puts the caret below its title.
                    if handle.focused(window, cx) {
                        let headings = view.snapshot.headings();
                        let list = headings.as_slice();
                        let at = list.partition_point(|h| h.lines.end <= bytes.start);
                        let start = list[at].lines.end;
                        let end = list.get(at + 1).map_or(view.words.len(), |h| h.lines.start);
                        if view.words[start..end].trim().is_empty() {
                            handle.open_line(
                                crate::sessions::fresh_line_at(&view.words, end),
                                window,
                                cx,
                            );
                        } else {
                            handle.jump_to(start, window, cx);
                        }
                    }
                    handle.mark_passage(bytes, window, cx);
                } else {
                    handle.show_passage(bytes, window, cx);
                }
                None
            } else if target.heading().is_some() && !view.snapshot.words.is_empty() {
                // Quotes and lists have drawn headings outside the outline.
                // Let the complete drawing decide whether one is missing.
                jump.destination =
                    DestinationState::Drawing(here, view.snapshot.revision, target.missing());
                None
            } else {
                Some(target.missing())
            }
        }
        DestinationState::Drawing(owner, revision, warning)
            if owner == here && revision == view.snapshot.revision =>
        {
            if jump.asked.missed() {
                Some(warning)
            } else {
                if jump.asked.pending().is_some() {
                    jump.destination = DestinationState::Drawing(owner, revision, warning);
                }
                None
            }
        }
        DestinationState::Missing(owner, revision, warning)
            if owner == here && revision == view.snapshot.revision =>
        {
            Some(warning)
        }
        DestinationState::Drawing(..) | DestinationState::Missing(..) => {
            // A later edit must not satisfy a request for an earlier draft.
            jump.asked.shown(None);
            None
        }
        _ => None,
    };
    if let Some(warning) = &target_notice {
        jump.destination = DestinationState::Missing(here, view.snapshot.revision, warning.clone());
    }
    if handle.focused(window, cx) {
        texts.writing(campaign_id, id);
    }
    let focus = host.jump(root).field(Field::Text, cx);
    let previous = view
        .choice_warning
        .map(|words| format!("\n{words}"))
        .unwrap_or_default();
    let missing = matches!(view.state, TextState::Missing);
    // Links in the editable words resolve from this file. Each embedded note
    // resolves its own links.
    let file = crate::lookup::NoteFile::of(&item.entry);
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
    let editor = kit::NoteEditor::new(
        host.id(("world-text", id.as_u128() as u64)),
        view.snapshot.clone(),
        crate::gui::links::links_in(
            root,
            cx,
            crate::gui::links::Host::World(id),
            host == Host::World,
        ),
    )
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
    .when(can_log && !missing, |editor| {
        let on_table = table_acts(host, id, cx);
        editor.on_table(move |act, window, cx| on_table(&act, window, cx))
    })
    .scroll_in(scroll)
    // An empty input can take the keyboard, but has no reader rows to
    // report a landing. The host ends its request when the visit changes.
    .when(!view.words.is_empty(), |editor| editor.lands(landing))
    .find(find)
    .on_note_link(follow)
    .on_destination(follow_destination(host, cx))
    .on_edit(move |edit, base, _, cx| {
        on_edit
            .update(cx, |root, cx| {
                text_edited(root, campaign_id, id, place, base, edit, cx)
            })
            .ok()
            .flatten()
    })
    .on_step(move |back, _, cx| {
        on_step
            .update(cx, |root, cx| {
                text_stepped(root, campaign_id, id, place, back, cx)
            })
            .ok()
            .flatten()
    });
    let warning = match &view.state {
        TextState::Writing => view
            .read_only
            .map(|words| kit::Message::new(kit::Tone::Warning, words).small()),
        TextState::Failed(words) if !root.has_draft_warning(campaign_id, id) => Some(
            kit::Message::new(kit::Tone::Error, words.clone())
                .small()
                .action(SplatRoot::retry_text(
                    host.id("world-text-retry"),
                    campaign_id,
                    id,
                    cx,
                )),
        ),
        TextState::Missing => Some(
            kit::Message::new(
                kit::Tone::Warning,
                format!(
                    "{} is gone from its folder. Your text waits here until it is back.{previous}",
                    item.entry.path
                ),
            )
            .small(),
        ),
        TextState::Failed(_) | TextState::Conflict { .. } => None,
    };
    let selected = handle.has_selection(cx);
    let review = &mut host.jump(root).comparison;
    if !matches!(view.state, TextState::Conflict { .. }) {
        *review = Default::default();
    }
    let notice = match view.state {
        TextState::Conflict { disk, seen_at } => Some(text_conflict(
            host,
            item,
            (view.snapshot, disk, seen_at),
            &previous,
            (review, handle),
            window,
            cx,
        )),
        TextState::Failed(_) | TextState::Missing => None,
        TextState::Writing => view.saved.then(|| {
            kit::status(&kit::Status::new(
                icons::OK,
                "Text saved to file",
                theme::colors().document.saved,
            ))
            .into_any_element()
        }),
    };
    kit::v_flex()
        .gap(theme::S)
        .w_full()
        .children(warning)
        .children(target_notice.map(|words| kit::Message::new(kit::Tone::Warning, words).small()))
        .child(kit::markdown::select::editor())
        .child(
            div()
                .w_full()
                .track_focus(&focus)
                // Escape clears a selection first. Without a selection it leaves
                // the reader's text and keeps Lookup open.
                .on_key_down(
                    cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                        if !selected
                            && event.keystroke.key == "escape"
                            && !event.keystroke.modifiers.modified()
                        {
                            window.focus(&root.focus, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }),
                )
                .child(editor),
        )
        .child(kit::markdown::select::end())
        .children(notice)
        .into_any_element()
}

/// Compare on request. Keep the review with this reader, even when both show the same draft.
fn text_conflict(
    host: Host,
    item: &Item,
    (snapshot, disk, seen_at): (Snapshot, Arc<str>, u64),
    previous: &str,
    (review, handle): (&kit::comparison::Review, kit::NoteHandle),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let revision = snapshot.revision;
    let action = review.action(seen_at, revision);
    let compared = review.shown(seen_at).map(|view| {
        div()
            .h(view.max_height.min(window.viewport_size().height * 0.52))
            .child(kit::DraftComparison::new(
                host.id(("world-text-conflict", seen_at)),
                view.draft.clone(),
                disk.clone(),
            ))
    });
    let draft = snapshot.words;
    let capture = draft.clone();
    let back = handle.clone();
    let toggle = action
        .button(host.id("world-text-compare"))
        .on_click(cx.listener(move |root, _, window, cx| {
            if let Some(campaign) = root.app.campaigns.active_id()
                && root
                    .app
                    .world_notes
                    .texts()
                    .same_conflict(campaign, id, seen_at, revision)
            {
                host.jump(root).comparison =
                    action.apply(seen_at, revision, capture.clone(), &disk);
                back.focus(window, cx);
                cx.notify();
            }
        }));
    kit::v_flex()
        .gap(theme::S)
        .w_full()
        .child(super::panes::conflict_message(
            format!(
                "{} changed on disk. Your draft is safe until you choose.{previous}",
                item.entry.name
            ),
            (
                host.id("world-text-copy"),
                host.id("world-text-overwrite"),
                host.id("world-text-reload"),
            ),
            draft,
            kit::outcome::DraftRisk::Undo,
            Some(toggle),
            cx,
            move |root, campaign, _, choice, window, cx| {
                let texts = root.app.world_notes.texts();
                if !texts.same_conflict(campaign.id, id, seen_at, revision) {
                    return;
                }
                match choice {
                    crate::design::DiskConflictChoice::Overwrite => {
                        match texts.overwrite(campaign, id) {
                            Ok(change) => {
                                host.reader(root).text_overwritten(campaign.id, id, change)
                            }
                            Err(error) => {
                                if let Some((now, local, disk)) = texts.comparison(campaign.id, id)
                                    && now != seen_at
                                {
                                    host.jump(root).comparison = kit::comparison::Compare::Refresh
                                        .apply(now, local.revision, local.words, &disk);
                                }
                                host.reader(root).text_refused(error);
                            }
                        }
                    }
                    crate::design::DiskConflictChoice::Reload => {
                        match texts.reload(campaign.id, id) {
                            Ok(()) => host.reader(root).text_reloaded(campaign.id, id),
                            Err(error) => host.reader(root).text_refused(error),
                        }
                    }
                }
                handle.focus(window, cx);
            },
        ))
        .children(
            (action == kit::comparison::Compare::Refresh)
                .then(|| kit::secondary_text("Out of date")),
        )
        .children(compared)
        .into_any_element()
}

/// Keep the actions below the title. The unsaved mark never precedes a control.
fn title_line(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    file: Option<crate::world::model::FileLineFacts>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let unsaved = root.app.world_note_unsaved(id) || root.app.world_page.has_name_draft(id);
    let pin = if host == Host::Lookup && root.app.lookup.reading_section().is_some() {
        None // Both buttons stay with the fixed Lookup controls.
    } else {
        crate::gui::pages::screen::placement::pin_button(root, id, host.id("world-pin"), cx)
    };
    let reader = &host.reader(root);
    let facts = reader.title_facts(item, index, Some(campaign));
    let mut actions = Vec::new();
    let action = |cx: &mut Context<SplatRoot>, act: TitleAct| {
        on_item::<gpui::ClickEvent>(cx, host, id, move |reader, item, index, campaign| {
            reader.press_title(act, item, index, Some(campaign));
            None
        })
    };
    if let Some(start) = &facts.start {
        actions.push(
            kit::Button::quiet(host.id("world-start-fight"), "Start fight")
                .icon(icons::RUN)
                .density(theme::Density::Read)
                .name(format!("Start a fight with {}", start.name))
                .blocked(reader.start_blocked)
                .on_click(action(cx, TitleAct::StartFight))
                .into_any_element(),
        );
    }
    if let Some(add) = &facts.add {
        let shown = add.addition(id);
        let button = kit::Button::quiet(host.id("world-add-to-fight"), "Add to fight");
        let button = if shown.is_none() {
            button.opens_form()
        } else {
            button
        };
        actions.push(
            button
                .icon(icons::ADD)
                .density(theme::Density::Read)
                .name(format!("Add {} to the fight", add.name))
                .on_click(action(cx, TitleAct::AddToFight(shown)))
                .into_any_element(),
        );
    }
    if let Some(pin) = pin {
        actions.push(pin);
    }
    if facts.add_log {
        let open = reader.log_view(item, index, campaign).is_some();
        actions.push(
            kit::Button::quiet(
                host.id("world-add-to-log"),
                if open { "Resume Log" } else { "Add to Log" },
            )
            .icon(icons::ADD_TO_LOG)
            .density(theme::Density::Read)
            .on_click(action(cx, TitleAct::AddToLog))
            .into_any_element(),
        );
        if !open
            && crate::world::stories::is_story(item)
            && let Some(shared) = root.app.lookup.index()
            && shared.generation() == index.generation()
            && let Some(at) = index.position(id)
            && !index.duplicate_world.contains_key(&item.entry.path)
        {
            actions.extend(super::stories::for_note(&shared, at, host, cx));
        }
    }
    let files = file.map(|line| {
        let path = campaign.path.join(&line.path);
        [
            kit::MenuItem::new(crate::design::outcome::EDIT_IN_OBSIDIAN)
                .detail(line.path)
                .on_click(cx.listener({
                    let path = path.clone();
                    move |root, _, _, cx| root.open_file(&kit::OpenFile::Edit(path.clone()), cx)
                })),
            kit::MenuItem::new(crate::design::outcome::SHOW_FILE).on_click(cx.listener(
                move |root, _, _, cx| root.open_file(&kit::OpenFile::Show(path.clone()), cx),
            )),
        ]
    });
    if crate::world::edit::editable_text(item, index) {
        actions.push(sections::menu(root, host, campaign.id, id, cx).into_any_element());
    }
    if host == Host::World {
        actions.extend(super::files::title_menu(root, id, files, cx));
        if root.pages.world.list.copied_title(id) {
            actions.push(kit::secondary_text("Copied").into_any_element());
        }
        if root.pages.world.hide_connections && has_connections(root, item, index) {
            actions.push(
                kit::Button::quiet("world-show-connections", "Show connections")
                    .density(theme::Density::Read)
                    .on_click(kit::clicked(cx, |root| {
                        root.pages.world.hide_connections = false
                    }))
                    .into_any_element(),
            );
        }
    } else if let Some([edit, show]) = files {
        actions.push(
            kit::MenuButton::more(
                host.id(("world-file-menu", id.as_u128() as u64)),
                host.id("world-file-more"),
                &item.entry.name,
            )
            .item(edit)
            .item(show)
            .into_any_element(),
        );
    }
    kit::v_flex()
        .w_full()
        .child(
            // The title and kind line, with the note's picture beside them when it has one.
            div().min_w_0().max_w_full().child(
                div()
                    .max_w(if host == Host::Lookup {
                        theme::READER_MEASURE
                    } else {
                        theme::LIST_MEASURE
                    })
                    .child(
                        if host == Host::Lookup
                            && !item.is_world_note()
                            && item.entry.kind != "world"
                        {
                            crate::gui::pages::reader::entry::lookup_head(item, &facts.title, cx)
                        } else {
                            crate::gui::pages::reader::entry::title_with_art(
                                &facts.title,
                                &facts.kind_line,
                                Some(&item.entry),
                                cx,
                            )
                        },
                    ),
            ),
        )
        .child(
            kit::wrapping_row()
                .gap(theme::XS)
                .children(actions)
                .when(unsaved, |row| {
                    row.child(kit::unsaved_mark(host.id("world-title-unsaved")))
                }),
        )
        .into_any_element()
}

/// `Add to Log`'s field under the title, while it is open: the stamp, then the field. Enter adds
/// the line. Escape leaves a typed draft in place.
fn log_field(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let reader = &mut host.reader(root);
    let view = reader.log_view(item, index, campaign)?;
    let (campaign_id, id) = (campaign.id, item.entry.id);
    if let Some(offer) = view.offer {
        let reveal = view.focus;
        reader.log_selected(campaign_id, id);
        let key = (campaign_id, id);
        let resume = kit::Button::secondary(host.id("world-resume-log"), "Resume draft").on_click(
            kit::clicked(cx, move |root| host.reader(root).choose_log(key, false)),
        );
        let start = kit::Button::secondary(host.id("world-start-log"), "Start new line").on_click(
            kit::clicked(cx, move |root| host.reader(root).choose_log(key, true)),
        );
        let kept = [view.stamp, view.reminder, Some(view.words)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        return Some(
            kit::v_flex()
                .relative()
                .max_w(theme::READER_MEASURE)
                .child(kit::body_text(format!("Unfinished Log · {kept}")))
                .child(kit::body_text(format!("New line · {offer}")))
                .child(kit::button::line([resume, start]))
                .when(reveal, |column| {
                    column.child(kit::reveal::reveal(kit::reveal::Align::Least))
                })
                .into_any_element(),
        );
    }
    if view.select || view.focus {
        reader.log_selected(campaign_id, id);
    }
    // Yield the keyboard to the page until the return control has been drawn.
    let enter = on_key(cx, move |root, campaign, index, window, cx| {
        let Some(at) = index.position(id) else {
            return;
        };
        let item = &index.items[at];
        if let Some(nav) = host.reader(root).log_enter(item, campaign) {
            host.take_nav(root, nav, index);
            window.focus(&root.focus, cx);
        }
    });
    let escape = on_key(cx, move |root, _, _, window, cx| {
        host.reader(root).discard_log(campaign_id, id, "");
        window.focus(&root.focus, cx);
    });
    let cancel = if view.words.is_empty() {
        kit::Button::quiet(host.id("world-log-cancel"), "Cancel")
            .reserve_label("Discard")
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                host.reader(root).discard_log(campaign_id, id, "");
            }))
    } else {
        let expected = view.words.clone();
        kit::Button::quiet(host.id("world-log-discard"), "Discard")
            .density(theme::Density::Read)
            .name("Discard Log line")
            .on_click(kit::clicked(cx, move |root| {
                host.reader(root).discard_log(campaign_id, id, &expected)
            }))
    };
    let empty = view.words.trim().is_empty();
    let field = kit::TextField::new(host.id(("world-log", id.as_u128() as u64)), view.words)
        .placeholder(if view.reminder.is_some() {
            "What happened?"
        } else {
            "Who heard what, and from whom?"
        })
        .name(view.name)
        .focus_selected(view.select)
        .focus(view.focus && !view.select)
        .on_change(on_words(cx, move |root, words| {
            host.reader(root).set_log_words(campaign_id, id, words);
        }))
        .on_enter(enter)
        .on_escape(escape);
    let add = kit::Button::secondary(
        host.id("world-log-add"),
        if view.reminder.is_some() {
            "Log and clear"
        } else {
            "Add"
        },
    )
    .density(theme::Density::Read)
    .blocked(empty.then_some("Type a Log line first."))
    .on_click(on_item(cx, host, id, |reader, item, _, campaign| {
        reader.log_enter(item, campaign)
    }));
    Some(
        kit::wrapping_row()
            .gap(theme::S)
            .pt(theme::S)
            .max_w(theme::READER_MEASURE)
            .when_some(view.reminder, |line, words| {
                line.child(kit::secondary_text(format!("DM only · {words}")).w_full())
            })
            .when_some(view.use_current, |line, label| {
                line.child(kit::button::line([kit::Button::quiet(
                    host.id("world-log-now"),
                    label,
                )
                .on_click(kit::clicked(cx, move |root| {
                    host.reader(root).use_current_stamp(campaign_id, id)
                }))]))
            })
            .when_some(view.stamp, |line, stamp| {
                line.child(kit::secondary_text(stamp))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.0))
                    .track_focus(&host.jump(root).field(Field::Log, cx))
                    .child(field),
            )
            // Keep both choices together when Lookup is narrow. Opening a Log
            // line must bring the choices into view along with its field.
            .child(kit::button::inline_form_actions(cancel, add))
            .when(view.more, |row| {
                row.child(
                    kit::Button::quiet(host.id("world-next-log"), "Next Log draft").on_click(
                        kit::clicked(cx, move |root| {
                            host.reader(root).next_log((campaign_id, id))
                        }),
                    ),
                )
            })
            .when(view.moved, |row| {
                row.child(
                    kit::Button::secondary(
                        host.id("world-log-moved"),
                        "Log and clear moved reminder",
                    )
                    .on_click(on_item(
                        cx,
                        host,
                        id,
                        |reader, item, _, campaign| reader.reconnect_reminder(item, campaign),
                    )),
                )
            })
            .relative()
            .children(
                (view.focus || view.select).then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
            )
            .into_any_element(),
    )
}

/// The file line, then every warning and repair of the note, at the reader measure.
fn faults(
    facts: &BodyFacts,
    host: Host,
    item: &Item,
    campaign: &Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let mut column = kit::v_flex().gap(theme::S).max_w(theme::READER_MEASURE);
    if let Some(line) = &facts.file_line {
        let path = campaign.path.join(&line.path);
        column = column.child(
            kit::wrapping_row()
                .gap_x(theme::S)
                .pt(theme::XS)
                .child(
                    kit::secondary_text(line.path.clone())
                        .when(!line.shared_name, |words| words.truncate()),
                )
                .when(line.editor, |links| {
                    links.child(kit::OpenFile::Edit(path.clone()).link(host.id("world-file-edit")))
                })
                .child(kit::OpenFile::Show(path).link(host.id("world-file-show"))),
        );
    }
    if let Some((reason, whole)) = &facts.unread {
        let mut message = kit::Message::new(kit::Tone::Warning, reason.clone());
        if facts.file_line.is_none() {
            let path = campaign.path.join(&item.entry.path);
            message = message.action(
                kit::Button::secondary(host.id("world-unread-edit"), "Edit in Obsidian")
                    .density(theme::Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.open_file(&kit::OpenFile::Edit(path.clone()), cx);
                    })),
            );
        }
        column = column.child(with_hint(host.id("world-unread"), message, whole));
    }
    for (at, (notice, whole)) in facts.notices.iter().enumerate() {
        column = column.child(with_hint(
            host.id(("world-notice", at)),
            kit::Message::new(kit::Tone::Warning, notice.clone()),
            whole,
        ));
    }
    if let Some((stem, file)) = &facts.rename {
        let mut message = kit::Message::new(
            kit::Tone::Warning,
            format!(
                "The file is {stem}.md, but the name is {}.",
                item.entry.name
            ),
        );
        let to_note = stem.clone();
        message = message.action(
            kit::Button::secondary(
                host.id("world-rename-note"),
                format!("Rename the note to {stem}"),
            )
            .density(theme::Density::Read)
            .on_click(on_item(
                cx,
                host,
                id,
                move |reader, item, index, campaign| {
                    reader.rename_note(campaign, item, index, &to_note)
                },
            )),
        );
        if let Some(to) = file {
            let name = to.rsplit('/').next().unwrap_or(to).to_owned();
            let to = to.clone();
            message = message.action(
                kit::Button::secondary(
                    host.id("world-rename-file"),
                    if facts.renaming {
                        "Checking the files…".to_owned()
                    } else {
                        format!("Rename the file to {name}")
                    },
                )
                .density(theme::Density::Read)
                .blocked(facts.rename_blocked)
                .on_click(act(cx, move |root, campaign, _, _, _| {
                    let Some(index) = root.app.lookup.index() else {
                        return;
                    };
                    let Some(at) = index.position(id) else {
                        return;
                    };
                    let item = std::sync::Arc::clone(&index.items[at]);
                    let waker = root.ctx.waker();
                    host.reader(root)
                        .rename_file(campaign, &item, index, &to, waker);
                })),
            );
        }
        column = column.child(message);
        if let Some(reason) = &facts.rename_refused {
            column = column.child(kit::Message::new(kit::Tone::Error, reason.clone()));
        }
    }
    if !facts.duplicates.is_empty() {
        let mut block = kit::v_flex().gap(theme::XS).child(kit::Message::new(
            kit::Tone::Warning,
            crate::world::model::duplicate_words(),
        ));
        for (at, (copy, words, help)) in facts.duplicates.iter().enumerate() {
            let copy = copy.clone();
            block = block.child(
                div()
                    .pl(theme::S + theme::ICON_SLOT)
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(theme::XS)
                    .child(
                        kit::Button::secondary(host.id(("world-separate", at)), words.clone())
                            .density(theme::Density::Read)
                            .on_click(act(cx, move |root, campaign, index, _, _| {
                                if let Some(nav) = host.reader(root).separate(campaign, &copy) {
                                    host.take_nav(root, nav, index);
                                }
                            })),
                    )
                    .when_some(help.clone(), |choice, help| choice.child(kit::help(help))),
            );
        }
        column = column.child(block.pb(theme::M));
    }
    for warning in &facts.warnings {
        column = column.child(kit::Message::new(kit::Tone::Warning, warning.clone()));
    }
    column.into_any_element()
}

/// A message with its whole words on hover.
fn with_hint(
    id: impl Into<gpui::ElementId>,
    message: kit::Message,
    whole: &str,
) -> impl IntoElement {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    div()
        .id(id.into())
        .tooltip(kit::tooltip::tip(SharedString::from(whole.to_owned())))
        .child(message)
}

/// Keep the common actions within one press, and offer the note type's other
/// suggestions in Add field. Set fields always have their own Change action.
fn values(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = theme::colors();
    let id = item.entry.id;
    let reader = &mut host.reader(root);
    let rows = reader.value_rows(item, index);
    // One Change column (AI1): `L` after the widest value, which wraps in the column when it is
    // wider than the reader's value room.
    let picker_key = reader.picker_view().map(|view| view.key);
    let mut column_width = px(0.);
    let rows = rows
        .into_iter()
        .map(|row| {
            let unset = row.value == ValueShown::NotSet;
            let (width, value) = display_value(host, item, row.key, row.value, index, window, cx);
            column_width = column_width.max(width);
            (row.key, row.label, row.blocked, unset, value)
        })
        .collect::<Vec<_>>();
    let column_width = column_width.min(VALUE_COLUMN) + px(1.0);
    let mut column = kit::v_flex().pt(theme::S).max_w(theme::READER_MEASURE);
    let mut add = Vec::new();
    let mut fields = Vec::new();
    let mut add_picker = false;
    let writable = crate::world::edit::editable(item, index);
    if let Some(key) = picker_key.filter(|&key| host.reader(root).has_creation(id, key)) {
        column = column.on_action(
            cx.listener(move |root, _: &crate::gui::Dismiss, window, cx| {
                if root.modal_open(window, cx)
                    || kit::field::typing(window)
                    || host.reader(root).field_creation_mut(id, key).is_none()
                {
                    cx.propagate();
                } else {
                    host.reader(root).escape();
                    cx.notify();
                }
            }),
        );
    }
    for (key, label, blocked, unset, value) in rows {
        if writable
            && let Some(field) = InlineField::of_key(key)
            && host.reader(root).field_words(field).is_some()
        {
            column = column.child(inline_field(root, host, item, field, false, window, cx));
            continue;
        }
        let pending = host.reader(root).has_creation(id, key);
        let open = pending && picker_key == Some(key);
        let change = move |cx: &mut Context<SplatRoot>| {
            on_item::<gpui::ClickEvent>(cx, host, id, move |reader, item, _, _| {
                if open {
                    reader.field_creation_mut(id, key)?;
                    reader.escape();
                } else if reader.showing() == Some(id) && reader.has_creation(id, key) == pending {
                    reader.press_change(key, item);
                }
                None
            })
        };
        let story_status = key == "status" && crate::world::stories::is_story(item);
        if writable && unset && !pending {
            add_picker |= picker_key == Some(key);
            // Keep the NPC's combat and group shortcuts. A story needs its
            // stage, and an event needs its dates. Other additions share one menu.
            let kind = crate::world::world_type(&item.entry);
            let quick = match key {
                "status" | "when" | "until" | "creature" => true,
                "home" | "part_of" => kind == crate::world::WorldType::NPC,
                "in" => kind != crate::world::WorldType::STORYLINE,
                _ => false,
            };
            if !quick {
                fields.push(
                    kit::MenuItem::new(label)
                        .blocked(blocked)
                        .on_click(change(cx)),
                );
                continue;
            }
            let action = if key == "part_of" { "Group" } else { label };
            add.push(
                kit::Button::quiet(change_id(host, key), action)
                    .name(format!("Change {label}"))
                    .blocked(blocked)
                    .icon(icons::ADD)
                    .density(theme::Density::Read)
                    .on_click(change(cx))
                    .into_any_element(),
            );
            continue;
        }
        if writable && story_status && blocked.is_none() {
            let mut menu = kit::MenuButton::new(
                host.id("story-status"),
                kit::Button::quiet(change_id(host, key), "Change")
                    .name(format!("Change {label}"))
                    .icon(icons::DOWN),
            );
            for stage in crate::world::stories::STAGES {
                menu = menu.item(
                    kit::MenuItem::new(stage)
                        .checked(crate::world::status(&item.entry).eq_ignore_ascii_case(stage))
                        .on_click(on_item(cx, host, id, move |page, item, index, campaign| {
                            if crate::world::status(&item.entry).eq_ignore_ascii_case(stage) {
                                return None;
                            }
                            page.press_change("status", item);
                            if page.field_words(InlineField::Status).is_none()
                                || page.field_unsaved(InlineField::Status)
                            {
                                return None;
                            }
                            page.set_field_text(
                                campaign.id,
                                InlineField::Status,
                                &stage.to_lowercase(),
                            );
                            page.save_field(InlineField::Status, item, index, campaign)
                        })),
                );
            }
            menu = menu.item(kit::MenuItem::new("Other…").on_click(on_item(
                cx,
                host,
                id,
                |page, item, _, _| {
                    page.press_change("status", item);
                    None
                },
            )));
            column = column.child(value_row(
                label,
                value,
                column_width,
                Some(menu.into_any_element()),
            ));
            continue;
        }
        let button = writable.then(|| {
            let action = if open {
                "Hide"
            } else if pending {
                "Resume"
            } else {
                "Change"
            };
            kit::Button::quiet(change_id(host, key), action)
                .name(format!("{action} {label}"))
                .blocked(if pending { None } else { blocked })
                .on_click(change(cx))
                .into_any_element()
        });
        column = column.child(value_row(label, value, column_width, button));
        if key == "in" && host.reader(root).place_chooser_open(item, index) {
            column = column.child(place_chooser(host, item, index, column_width, cx));
        }
        if picker_key == Some(key) {
            column = column.child(picker(root, host, item, index, window, cx));
        }
    }
    let edit =
        |reader: &mut crate::world::Reader, item: &Item, index: &ContentIndex, _: &Campaign| {
            reader.edit_text_fields(item, index);
            None
        };
    if fields.is_empty() && writable && !host.reader(root).has_open_fields() {
        add.push(
            kit::Button::quiet(host.id("world-edit-fields"), "Edit text fields")
                .density(theme::Density::Read)
                .on_click(on_item(cx, host, id, edit))
                .into_any_element(),
        );
    } else if !fields.is_empty() {
        let mut menu = kit::MenuButton::new(
            host.id("world-fields"),
            kit::Button::quiet(host.id("world-add-field"), "Add field")
                .icon(icons::DOWN)
                .density(theme::Density::Read),
        )
        .item(kit::MenuItem::new("Edit text fields").on_click(on_item(cx, host, id, edit)));
        for (at, field) in fields.into_iter().enumerate() {
            menu = menu.item(if at == 0 { field.rule_before() } else { field });
        }
        add.push(menu.into_any_element());
    }
    if !add.is_empty() {
        column = column.child(kit::wrapping_row().gap_x(theme::XS).children(add));
    }
    if add_picker {
        column = column.child(picker(root, host, item, index, window, cx));
    }
    if crate::world::fights(&item.entry) {
        let reader = &host.reader(root);
        if let Some((arrival, initiative)) = reader.in_run_of(id) {
            let words = format!(
                "In the run · initiative {}",
                initiative.map_or_else(|| "unknown".to_owned(), |n| n.to_string())
            );
            column = column.child(
                kit::status_link(
                    host.id("world-in-run"),
                    kit::Status::new(icons::RUN, words, c.accent),
                )
                .on_click(kit::clicked(cx, move |root| {
                    host.reader(root).press_in_run(arrival);
                })),
            );
        } else if let Some(join) = join_form(root, host, item, index, campaign, cx) {
            column = column.child(join);
        }
    }
    column.into_any_element()
}

/// Build each value once. Its width travels with the words and type that produced it.
fn display_value(
    host: Host,
    item: &Item,
    key: &'static str,
    value: ValueShown,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (gpui::Pixels, AnyElement) {
    use theme::Type::{Body, Small};
    let c = theme::colors();
    let id = item.entry.id;
    let words = |ty, color, text: String| {
        (
            kit::measure::width(window, ty, &text),
            kit::text(ty, color, text).into_any_element(),
        )
    };
    let mut object = |key, name, at: usize| {
        let to = index.items[at].entry.id;
        let link = kit::Link::object(host.id(key), name, index.destination_of(to))
            .wrap()
            .on_click(on_item(cx, host, id, go(to)));
        (link.width(window), link.into_any_element())
    };
    match value {
        ValueShown::Link(at, name) => object((key, at), name, at),
        ValueShown::PlaceChoices(text) => {
            let link = kit::Link::new(host.id("world-place-choices"), text)
                .wrap()
                .on_click(kit::clicked(cx, move |root| {
                    host.reader(root).toggle_place_choices(id)
                }));
            let width = kit::measure::icon_width(window, Body, icons::WARN)
                + theme::XS
                + link.width(window);
            (
                width,
                kit::h_flex()
                    .gap(theme::XS)
                    .child(kit::icon(icons::WARN, Body, c.result.warning))
                    .child(link)
                    .into_any_element(),
            )
        }
        ValueShown::Missing(name) => missing(&name, window),
        ValueShown::NotSet => words(Small, c.muted, "not set".into()),
        ValueShown::NotRead => words(Small, c.result.warning, "not read".into()),
        ValueShown::Words(text) if key == "image" => {
            let target = crate::world::image_target(&item.entry).unwrap_or(&text);
            match index.image(target) {
                crate::world::ImageFound::Found(path) => {
                    let size = theme::XXL * 3.0;
                    let width = kit::measure::width(window, Small, target).max(size);
                    let preview = kit::markdown::image_preview(
                        host.id(gpui::ElementId::Name(format!("world-image-{id}").into())),
                        path.to_owned(),
                        target.to_owned(),
                        size,
                    );
                    (
                        width,
                        kit::v_flex()
                            .gap(theme::XS)
                            .child(preview)
                            .child(kit::secondary_text(target.to_owned()))
                            .into_any_element(),
                    )
                }
                found => words(
                    Small,
                    c.result.warning,
                    crate::world::image_words(&found, target, str::to_owned),
                ),
            }
        }
        ValueShown::Words(text) => words(Body, c.text, text),
        ValueShown::Groups(groups) => {
            let mut width = px(0.);
            let mut row = kit::wrapping_row().gap_x(theme::S);
            for (n, (name, target)) in groups.into_iter().enumerate() {
                let (size, value) = match target {
                    Some(at) => object((key, n), name, at),
                    None => missing(&name, window),
                };
                width = width.max(size);
                row = row.child(value);
            }
            (width, row.into_any_element())
        }
    }
}

/// A missing value: its name with the warning mark, then ` · Not found`, in the warning colour.
fn missing(name: &str, window: &Window) -> (gpui::Pixels, AnyElement) {
    let warning = theme::colors().result.warning;
    let mut width = px(0.);
    let mut part = |ty, words: SharedString| {
        width += kit::measure::width(window, ty, &words);
        kit::text(ty, warning, words)
    };
    let row = kit::flex_row()
        .flex_wrap()
        .items_baseline()
        .child(
            part(theme::Type::Body, missing_text(name).into())
                .min_w_0()
                .max_w_full(),
        )
        .child(part(
            theme::Type::Small,
            crate::world::model::NOT_FOUND_WORDS.into(),
        ));
    (width, row.into_any_element())
}

/// Both readers use the same label column.
pub(super) fn value_label(label: &str) -> gpui::Div {
    let label = match label {
        "Disposition toward party" => "Disposition",
        _ => label,
    };
    div()
        .w(px(LABEL_COLUMN))
        .pr(theme::S)
        .flex_none()
        .child(kit::secondary_text(label.to_owned()))
}

/// A labelled value: the muted label column, the value, then its Change `L` after it.
fn value_row(
    label: &str,
    value: AnyElement,
    width: gpui::Pixels,
    change: Option<AnyElement>,
) -> impl IntoElement {
    kit::wrapping_row()
        .pl(theme::XS)
        .min_h(theme::Density::Scan.row())
        .child(value_label(label))
        .child(
            kit::flex_row()
                .items_center()
                .min_w_0()
                .max_w_full()
                .child(div().w(width).min_w_0().flex_shrink(1.0).child(value))
                .when_some(change, |row, change| {
                    row.child(div().flex_none().pl(theme::L).child(change))
                }),
        )
}

/// The place link's chooser: each file it matches, with `Always use this one` in the Change
/// column while the pane has room, else under the file.
fn place_chooser(
    host: Host,
    item: &Item,
    index: &ContentIndex,
    width: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .pl(px(LABEL_COLUMN) + theme::XS)
        .child(kit::secondary_text(format!(
            "{} Choose one.",
            crate::lookup::card::LINK_MANY
        )));
    for at in crate::world::model::place_choices(index, id) {
        let path = index.items[at].entry.path.clone();
        let to = index.items[at].entry.id;
        column = column.child(
            kit::wrapping_row()
                .child(
                    // The file fills the value column, so its action starts in the Change
                    // column. Where the row has no room for both (Lookup's panel), the action
                    // takes the next line rather than run over the file: a link does not wrap
                    // inside a row (kit `Link::wrap`).
                    div().flex_none().min_w(width).child(
                        kit::Link::object(
                            host.id(("world-place-file", at)),
                            path.clone(),
                            index.destination_of(to),
                        )
                        .wrap()
                        .on_click(on_item(cx, host, id, go(to))),
                    ),
                )
                .child(
                    div().pl(theme::L).flex_none().child(
                        kit::Button::secondary(
                            host.id(("world-place-use", at)),
                            "Always use this one",
                        )
                        .density(theme::Density::Read)
                        .name(format!("Always use {path}"))
                        .on_click(on_item(
                            cx,
                            host,
                            id,
                            move |reader, item, index, campaign| {
                                let at = index.position(to)?;
                                reader.choose_place(campaign, item, index, at)
                            },
                        )),
                    ),
                ),
        );
    }
    column.into_any_element()
}

/// The open picker of a value: a `kit::Picker` over the campaign's notes (Place, Part of) or
/// creatures (Stat block). A blank search starts with Clear value. When a new note
/// can be created, put matches first, then Clear value and Create. Part of also shows
/// Remove and Cancel. The other pickers close as their search closes.
fn picker(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let reader = &mut host.reader(root);
    let Some(view) = reader.picker_view() else {
        return div().into_any_element();
    };
    let key = view.key;
    if let Some(creation) = reader.field_creation_mut(item.entry.id, key) {
        return relationships::preview(host, item.entry.id, key, creation, index, window, cx);
    }
    let picker_id = host.id(gpui::ElementId::Name(format!("world-picker-{key}").into()));
    if view.focus {
        reader.picker_focused();
        kit::picker::open(picker_id.clone(), window, cx);
    } else if !is_link_list(key) && !kit::menu::is_open(&picker_id, window, cx) {
        // Its search closed with no choice (Escape, a press outside): so does the picker, and
        // its trigger with it. The picker gives the keyboard back to the Change button or empty row
        // that opened it.
        reader.escape();
        window.refresh();
        return div().into_any_element();
    }
    let leave_out = reader.picker_leave_out(item, index);
    let removes = reader.picker_removes(item, index);
    let id = item.entry.id;
    let pick = move |cx: &mut Context<SplatRoot>, pick: PickAct| {
        on_item::<gpui::ClickEvent>(cx, host, id, move |reader, item, index, campaign| {
            reader.pick_and_change(pick.clone(), item, index, campaign)
        })
    };
    let (trigger, placeholder) = match key {
        "in" => ("Place", "Choose a place"),
        "home" => ("Home base", "Choose a home base"),
        "part_of" => ("Add to a group", "Add to a group"),
        "creature" => ("Stat block", "Choose a stat block"),
        _ => (crate::world::field_label(key, item), view.label),
    };
    let mut part = kit::Picker::new(
        picker_id,
        trigger,
        ValueChoices {
            key,
            leave_out: leave_out.clone(),
        },
        cx,
    )
    .search_name(view.label)
    .placeholder(placeholder)
    .clear("Clear value");
    // The value now: the note's place or stat block. Part of has several: its first group
    // stands for them, so `Clear value` is not marked while it has one (the groups are left
    // out of the rows, so no row is marked either).
    let now = if is_link_list(key) {
        leave_out.get(1).and_then(|group| index.position(*group))
    } else {
        host.reader(root)
            .value_rows(item, index)
            .into_iter()
            .find(|row| row.key == key)
            .and_then(|row| match row.value {
                ValueShown::Link(at, _) => Some(at),
                _ => None,
            })
    };
    if let Some(at) = now {
        let words = if is_link_list(key) {
            placeholder.to_owned()
        } else {
            index.items[at].entry.name.clone()
        };
        part = part.chosen(words, Some(index.items[at].entry.id));
    }
    if let Some(definition) = crate::world::field_creation(key) {
        part = part.create(definition.command).create_alternate(
            "Create by type…",
            move |root, words, window, cx| {
                if let Some((campaign, index)) = super::world(root)
                    && let Some(at) = index.position(id)
                {
                    let place =
                        relationships::parent(root, host, index.items[at].entry.id, key, &index);
                    let reader = host.reader(root);
                    reader.preview_field_creation(campaign.id, &index.items[at], key, words, place);
                    if reader.field_creation_mut(id, key).is_some() {
                        kit::menu::open_popup(relationships::type_menu(host), window, cx);
                    }
                }
            },
        );
    }
    let part = part.on_pick(move |root, pick, _, cx| {
        let Some((campaign, index)) = super::world(root) else {
            return kit::Answer::Took;
        };
        let Some(at) = index.position(id) else {
            return kit::Answer::Took;
        };
        if host.reader(root).showing() != Some(id)
            || host
                .reader(root)
                .picker_view()
                .is_none_or(|view| view.key != key)
        {
            return kit::Answer::Took;
        }
        let act = match pick {
            kit::Pick::Row(to) => match index.position(to) {
                Some(to) if key != "creature" && index.items[to].entry.kind != "world" => {
                    return kit::Answer::Refused(NEEDS_TYPE.into());
                }
                Some(to) => PickAct::Match(to),
                None => return kit::Answer::Took,
            },
            kit::Pick::Clear => PickAct::Clear,
            kit::Pick::Create(words) => {
                PickAct::Create(words, relationships::parent(root, host, id, key, &index))
            }
        };
        let item = &index.items[at];
        let reader = host.reader(root);
        let nav = reader.pick_and_change(act, item, &index, &campaign);
        if let Some(error) = reader.take_picker_refusal() {
            return kit::Answer::Refused(error.into());
        }
        if let Some(nav) = nav {
            host.take_nav(root, nav, &index);
        }
        cx.notify();
        kit::Answer::Took
    });
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .py(theme::S)
        .max_w(theme::FORM_WIDTH)
        .child(part);
    if is_link_list(key) {
        for (at, name) in removes.into_iter().enumerate() {
            column = column.child(kit::button::line([kit::Button::quiet(
                host.id(("world-pick-remove", at)),
                name,
            )
            .on_click(pick(cx, PickAct::Remove(at)))]));
        }
        column = column.child(kit::button::line(vec![
            kit::Button::quiet(host.id("world-pick-cancel"), "Cancel")
                .on_click(pick(cx, PickAct::Cancel)),
        ]));
    }
    column.into_any_element()
}

fn change_id(host: Host, key: &str) -> gpui::ElementId {
    host.id(gpui::ElementId::Name(format!("world-change-{key}").into()))
}

pub(crate) const NEEDS_TYPE: &str = "Give this note a type in World before linking it here.";

/// The indexed choices, excluding the note itself and its existing groups.
struct ValueChoices {
    key: &'static str,
    leave_out: Vec<Uuid>,
}

/// A parent for a new note must be a location that still resolves.
pub(crate) fn place_choices(note: Uuid) -> impl kit::PickerSource<SplatRoot, Key = Uuid> {
    ValueChoices {
        key: "new_parent",
        leave_out: vec![note],
    }
}

/// A search or generated card has no source note to exclude. Its parent
/// stays with that search or card, independent of the open World note.
pub(crate) fn creation_place(
    id: &'static str,
    current: Option<&crate::world::SuggestedPlace>,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
    choose: impl Fn(&mut SplatRoot, Option<crate::world::SuggestedPlace>) + 'static,
) -> Option<AnyElement> {
    if current.is_none() && !crate::world::SuggestedPlace::available(index) {
        return None;
    }
    Some(kit::world_type::place(
        id,
        kit::world_type::Place::Suggested(current),
        index,
        place_choices(Uuid::nil()),
        cx,
        move |root, place| {
            let place = place.and_then(|id| {
                crate::world::SuggestedPlace::picked(root.app.lookup.index().as_deref()?, id)
            });
            choose(root, place);
        },
    ))
}

impl ValueChoices {
    fn list<'a>(&self, index: &'a ContentIndex) -> &'a ChoiceList<Uuid> {
        let choices = index.world_lists();
        match self.key {
            "in" | "home" | "connected_locations" | "territory" | "relevant_locations" => {
                &choices.places
            }
            "new_parent" => &choices.parents,
            "creature" => &choices.creatures,
            "member" => &choices.members,
            _ => &choices.notes,
        }
    }
}

/// Blank lists keep their order. Typed searches rank names before picking.
enum ValueMatches {
    Listed(Found),
    Ranked(Vec<usize>),
    Notes {
        ranked: Vec<usize>,
        words: String,
        unavailable: bool,
    },
}

impl kit::PickerSource<SplatRoot> for ValueChoices {
    type Key = Uuid;
    type Matches = Option<ValueMatches>;
    type Revision = Option<u64>;

    fn revision(&self, root: &SplatRoot) -> Option<u64> {
        root.app.lookup.index().map(|index| index.generation())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Option<ValueMatches> {
        let index = root.app.lookup.index()?;
        if self.key == "creature" && !words.trim().is_empty() {
            let mut ranked = index.creatures_matching(words, usize::MAX);
            ranked.retain(|&at| !self.leave_out.contains(&index.items[at].entry.id));
            return Some(ValueMatches::Ranked(ranked));
        }
        if !words.is_empty() {
            // The filter's index includes aliases, paths and plain notes. Only
            // the title and aliases can choose a match for a relationship.
            let names = index.filter_options(crate::lookup::filters::Op::Mentions);
            let found = names.find(words, &[]);
            let list = self.list(&index);
            let mut unavailable = false;
            let mut ranked = (0..found.len())
                .filter_map(|row| {
                    let at = *names.key_at(found.place(row)?)?;
                    let item = &index.items[at];
                    let (tier, _) = item.name_match(words)?;
                    let key = item.entry.id;
                    if !item.is_campaign_file() {
                        return None;
                    }
                    let excluded = self.leave_out.contains(&key);
                    if excluded || list.place(&key).is_none() {
                        if self.key == "new_parent" || tier != 0 {
                            return None;
                        }
                        unavailable = true;
                        if excluded {
                            return None;
                        }
                    }
                    Some((tier, list.place(&key).unwrap_or(usize::MAX), at))
                })
                .collect::<Vec<_>>();
            ranked.sort_unstable();
            return Some(ValueMatches::Notes {
                ranked: ranked.into_iter().map(|(_, _, at)| at).collect(),
                words: words.to_owned(),
                unavailable,
            });
        }
        Some(ValueMatches::Listed(
            self.list(&index).find(words, &self.leave_out),
        ))
    }

    fn count(&self, found: &Option<ValueMatches>) -> usize {
        match found {
            Some(ValueMatches::Listed(found)) => found.len(),
            Some(ValueMatches::Ranked(ranked) | ValueMatches::Notes { ranked, .. }) => ranked.len(),
            None => 0,
        }
    }

    fn ranked(&self, _: &Self::Matches) -> bool {
        self.key != "creature"
    }

    fn preselect(
        &self,
        root: &SplatRoot,
        found: &Option<ValueMatches>,
        words: &str,
        _: bool,
    ) -> Option<usize> {
        let Some(ValueMatches::Notes {
            ranked,
            unavailable,
            ..
        }) = found
        else {
            return Some(0);
        };
        (!*unavailable
            && (ranked.is_empty() || root.app.lookup.index()?.unique_first(ranked, words)))
        .then_some(0)
    }

    fn allow_create(&self, _: &SplatRoot, found: &Option<ValueMatches>, words: &str) -> bool {
        !crate::lookup::filters::Query::parse(words).filtered()
            && !matches!(
                found,
                None | Some(ValueMatches::Notes {
                    unavailable: true,
                    ..
                })
            )
    }

    fn create_detail(&self, root: &SplatRoot, words: &str) -> Option<kit::picker::Detail> {
        let kind = crate::world::field_creation(self.key)?.kind();
        let index = root.app.lookup.index()?;
        let path = crate::world::new_entry_path(Some(&index), words, &kind);
        Some(kit::picker::Detail::Path(path.into()))
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Option<ValueMatches>,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        let (Some(index), Some(found)) = (root.app.lookup.index(), found) else {
            return Vec::new();
        };
        let list = self.list(&index);
        let rows = match found {
            ValueMatches::Notes { ranked, words, .. } => {
                return range
                    .filter_map(|row| {
                        let at = *ranked.get(row)?;
                        let item = &index.items[at];
                        let entry = &item.entry;
                        let alias = item.matched_alias(words);
                        let mut title = match alias {
                            Some(alias) => format!("{alias} → {}", entry.name),
                            None => entry.name.clone(),
                        };
                        let tier = item.name_match(words)?.0;
                        let tied = [row.checked_sub(1), Some(row + 1)]
                            .into_iter()
                            .flatten()
                            .filter_map(|other| ranked.get(other))
                            .any(|&other| {
                                index.items[other]
                                    .name_match(words)
                                    .is_some_and(|m| m.0 == tier)
                            });
                        let blocked = list.place(&entry.id).is_none();
                        let detail = (alias.is_some() || tied || blocked).then(|| {
                            let kind = crate::world::type_label(&crate::world::world_type(entry));
                            title.push_str(&format!(" · {kind}"));
                            if blocked {
                                title.push_str(" · Unavailable");
                            }
                            kit::picker::Detail::Path(entry.path.clone().into())
                        });
                        Some(kit::PickerRow {
                            key: entry.id,
                            words: title.into(),
                            detail,
                        })
                    })
                    .collect();
            }
            ValueMatches::Listed(found) => list.rows(found, range),
            ValueMatches::Ranked(ranked) => ranked
                .get(range.start.min(ranked.len())..range.end.min(ranked.len()))
                .unwrap_or_default()
                .iter()
                .filter_map(|&at| list.get(&index.items[at].entry.id))
                .collect(),
        };
        let file = if self.key == "creature" {
            kit::picker::Detail::Words
        } else {
            kit::picker::Detail::Path
        };
        rows.into_iter()
            .map(|row| kit::PickerRow::choice(row, Some("Note"), file))
            .collect()
    }

    fn position(
        &self,
        root: &SplatRoot,
        found: &Option<ValueMatches>,
        key: &Uuid,
    ) -> Option<usize> {
        let index = root.app.lookup.index()?;
        match found.as_ref()? {
            ValueMatches::Listed(found) => self.list(&index).position(found, key),
            ValueMatches::Ranked(ranked) | ValueMatches::Notes { ranked, .. } => ranked
                .iter()
                .position(|&at| index.items[at].entry.id == *key),
        }
    }
}

/// Enter, the focused shortcut and the button commit this field only. Escape leaves
/// unfinished words where the DM can return to them.
fn inline_field(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    key: InlineField,
    reviewing: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let reader = host.reader(root);
    let focused = host.focused_field(window) == Some(key);
    let Some(words) = reader.field_words(key).map(str::to_owned) else {
        return div().into_any_element();
    };
    let label = key.label(item);
    let (input_id, example) = (key.input_id(), key.hint());
    let select = reader.take_inline_select(key);
    let unsaved = reader.field_unsaved(key);
    let id = item.entry.id;
    // A choice commits just this value. Keep a rejected save in the normal
    // draft editor below, with its retry and discard actions.
    if key == InlineField::Visibility && !unsaved {
        let menu_id = host.id("world-visibility-menu");
        if select {
            kit::menu::open_popup(menu_id.clone(), window, cx);
        } else if !kit::menu::is_open(&menu_id, window, cx) {
            reader.close_field(id, key);
            window.refresh();
            return div().into_any_element();
        }
        let mut menu = kit::MenuButton::new(
            menu_id,
            kit::Button::quiet(host.id(input_id), label).icon(icons::DOWN),
        );
        for choice in crate::world::VISIBILITY.iter().copied().chain([""]) {
            let title = if choice.is_empty() {
                "Clear value"
            } else {
                choice
            };
            menu = menu.item(
                kit::MenuItem::new(title)
                    .checked(words.eq_ignore_ascii_case(choice))
                    .on_click(on_item(
                        cx,
                        host,
                        id,
                        move |reader, item, index, campaign| {
                            if reader.field_words(key).is_none() || reader.field_unsaved(key) {
                                return None;
                            }
                            reader.set_field_text(campaign.id, key, choice);
                            if reader.field_unsaved(key) {
                                reader.save_field(key, item, index, campaign)
                            } else {
                                reader.close_field(id, key);
                                None
                            }
                        },
                    )),
            );
        }
        return menu.into_any_element();
    }
    let save = move |cx: &mut Context<SplatRoot>| {
        on_item::<gpui::ClickEvent>(cx, host, id, move |reader, item, index, campaign| {
            reader.save_field(key, item, index, campaign)
        })
    };
    let enter = on_item::<gpui::ClickEvent>(cx, host, id, move |reader, item, index, campaign| {
        reader.accept_field(key, item, index, campaign)
    });
    let cancel = if unsaved {
        let expected = words.clone();
        kit::Button::quiet(host.id(("world-field-discard", key as u64)), "Discard")
            .reserve_label("Discard")
            .name(format!("Discard {}", key.key()))
            .on_click(on_item(cx, host, id, move |reader, _, _, campaign| {
                reader.discard_inline(campaign.id, id, key, &expected);
                None
            }))
    } else {
        kit::Button::quiet(host.id(("world-field-cancel", key as u64)), "Cancel")
            .reserve_label("Discard")
            .name(format!("Cancel {}", key.key()))
            .on_click(kit::clicked(cx, move |root| {
                host.reader(root).close_field(id, key)
            }))
    };
    let relationship = (key == InlineField::Relationships).then(|| {
        kit::Picker::new(
            host.id(("world-relation", id.as_u128() as u64)),
            "Link a note",
            ValueChoices {
                key: key.key(),
                leave_out: vec![id],
            },
            cx,
        )
        .search_name("Find a related note")
        .placeholder("Link a note")
        .on_pick(move |root, pick, _, cx| {
            let Some((campaign, index)) = super::world(root) else {
                return kit::Answer::Took;
            };
            let kit::Pick::Row(to) = pick else {
                return kit::Answer::Took;
            };
            let Some(at) = index.position(to) else {
                return kit::Answer::Took;
            };
            let reader = host.reader(root);
            if reader.showing() != Some(id) {
                return kit::Answer::Took;
            }
            let Some(current) = reader.field_words(key) else {
                return kit::Answer::Took;
            };
            let Some(words) = crate::world::add_relationship(current, &index.link_to(at)) else {
                return kit::Answer::Refused("Type a role before choosing a note.".into());
            };
            reader.set_field_text(campaign.id, key, &words);
            cx.notify();
            kit::Answer::Took
        })
    });
    let field = kit::TextField::new(host.id((input_id, id.as_u128() as u64)), words)
        .name(label)
        .placeholder(example)
        .focus(select && unsaved)
        .focus_selected(select && !unsaved)
        .on_change(on_words(cx, move |root, words| {
            let Some(campaign_id) = root.app.campaigns.active_id() else {
                return;
            };
            let reader = host.reader(root);
            if reader.showing() == Some(id) && reader.field_words(key).is_some() {
                reader.set_field_text(campaign_id, key, words);
            }
        }))
        .on_enter(move |window, cx| enter(&gpui::ClickEvent::default(), window, cx))
        .on_escape(on_key(cx, move |root, _, _, window, cx| {
            let reader = host.reader(root);
            if !reader.field_unsaved(key) {
                reader.close_field(id, key);
            }
            window.focus(&root.focus, cx);
        }));
    let error = reader.field_error(key);
    let save = kit::Button::primary_when(
        host == Host::World && focused && unsaved,
        host.id(("world-save-field", key as u64)),
        format!("Save {}", label.to_lowercase()),
    )
    .key_when("Ctrl+S", focused)
    .blocked(
        error
            .clone()
            .or_else(|| reviewing.then(|| "Review the other change first.".to_owned()))
            .or_else(|| (!unsaved).then(|| "No changes to save.".to_owned())),
    )
    .on_click(save(cx));
    let error = error.or_else(|| reader.field_failure(key).map(str::to_owned));
    let mut context = gpui::KeyContext::default();
    context.set(host.inline_context(), key.key());
    kit::wrapping_row()
        .max_w(theme::READER_MEASURE)
        .gap_y(theme::XS)
        .pl(theme::XS)
        .key_context(context)
        .child(value_label(label))
        .child(
            div()
                .flex_basis(px(120.0))
                .flex_grow(1.0)
                .min_w_0()
                .child(field),
        )
        .children(relationship)
        .child(kit::button::form_actions(cancel, save).pl(theme::L))
        .when_some(error, |row, error| {
            row.child(
                div()
                    .w_full()
                    .child(kit::Message::new(kit::Tone::Error, error).small()),
            )
        })
        .into_any_element()
}

/// The form that adds an NPC with no stat block to the run.
fn join_form(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = theme::colors();
    let view = host.reader(root).join_view(item, index, Some(campaign))?;
    let id = item.entry.id;
    let join = move |cx: &mut Context<SplatRoot>, act: JoinAct| {
        on_item::<gpui::ClickEvent>(cx, host, id, move |reader, item, index, campaign| {
            reader.join_act(act.clone(), item, index, Some(campaign))
        })
    };
    let words = move |cx: &mut Context<SplatRoot>, make: fn(String) -> JoinAct| {
        on_words(cx, move |root, words| {
            if let Some((campaign, index)) = super::world(root)
                && let Some(at) = index.position(id)
            {
                let _ = host.reader(root).join_act(
                    make(words.to_owned()),
                    &index.items[at],
                    &index,
                    Some(&campaign),
                );
            }
        })
    };
    let mut form = kit::v_flex()
        .gap(theme::S)
        .pt(theme::M)
        .max_w(theme::FORM_WIDTH)
        .child(kit::text(theme::Type::Strong, c.text, view.title));
    let chosen_none = view.stat_block.is_none();
    let mut picker = kit::Picker::new(
        host.id(("world-join-stat", id.as_u128() as u64)),
        "Stat block",
        ValueChoices {
            key: "creature",
            leave_out: Vec::new(),
        },
        cx,
    )
    .placeholder("Choose a stat block")
    .search_name("Find a stat block");
    if let Some((at, name)) = view.stat_block {
        picker = picker.chosen(name, Some(index.items[at].entry.id));
    }
    form = form.child(kit::field(
        "Stat block",
        None,
        None,
        picker.on_pick(move |root, pick, _, cx| {
            if let kit::Pick::Row(chosen) = pick
                && let Some((campaign, index)) = super::world(root)
                && let Some(at) = index.position(id)
                && let Some(chosen) = index.position(chosen)
            {
                host.reader(root).join_act(
                    JoinAct::Choose(chosen),
                    &index.items[at],
                    &index,
                    Some(&campaign),
                );
                cx.notify();
            }
            kit::Answer::Took
        }),
    ));
    if let Some(save) = view.save {
        form = form.child(
            kit::Checkbox::new(
                host.id("world-join-save"),
                "Save this as their stat block",
                save,
            )
            .on_click(join(cx, JoinAct::Save(!save))),
        );
    }
    if view.sides.len() > 1 {
        form = form.child(kit::field(
            "Side",
            None,
            None,
            kit::Dropdown::keyed(
                host.id("world-join-side"),
                "Side",
                kit::menu::side_options(view.sides.clone()),
                Some(view.side.clone()),
            )
            .on_select(kit::on_edit(cx, move |root, side: &String| {
                if let Some((campaign, index)) = super::world(root)
                    && let Some(position) = index.position(id)
                {
                    let _ = host.reader(root).join_act(
                        JoinAct::Side(side.clone()),
                        &index.items[position],
                        &index,
                        Some(&campaign),
                    );
                }
            })),
        ));
    }
    let reveal = host.jump(root).reveal_initiative.take() == Some(id);
    form = form.child(kit::reveal::revealed(
        kit::field(
            "Initiative",
            Some("Leave empty to roll it.".into()),
            view.initiative_error.map(Into::into),
            kit::TextField::new(
                host.id(("world-join-initiative", id.as_u128() as u64)),
                view.initiative,
            )
            .name("Initiative")
            .width(theme::L * 5.0)
            .on_change(words(cx, JoinAct::Initiative))
            .on_enter(on_key(cx, move |root, campaign, index, _, _| {
                host.jump(root).reveal_initiative = Some(id);
                if let Some(at) = index.position(id)
                    && let Some(nav) = host.reader(root).join_act(
                        JoinAct::Add,
                        &index.items[at],
                        index,
                        Some(campaign),
                    )
                {
                    host.take_nav(root, nav, index);
                }
            })),
        ),
        reveal.then_some(kit::reveal::Align::Least),
    ));
    let blocked = chosen_none
        .then_some("Choose a stat block first.")
        .or(view.initiative_error);
    form = form.child(kit::button::form_actions(
        kit::Button::quiet(host.id("world-join-cancel"), "Cancel")
            .density(theme::Density::Read)
            .on_click(join(cx, JoinAct::Cancel)),
        kit::Button::secondary(host.id("world-join-add"), "Add to fight")
            .density(theme::Density::Read)
            .blocked(blocked)
            .on_click(join(cx, JoinAct::Add)),
    ));
    Some(form.into_any_element())
}

/// A duplicate note's values, read only.
fn duplicate_values(
    host: Host,
    item: &Item,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut column = kit::v_flex();
    for row in crate::world::Reader::duplicate_rows(item, index) {
        let (_, value) = display_value(host, item, row.key, row.value, index, window, cx);
        column = column.child(value_row(row.label, value, VALUE_COLUMN, None));
    }
    column.into_any_element()
}

/// A plain note's text, by its sections (the first heading is the title).
/// A note link follows from this note (a link to several notes
/// waits for the DM's choice); a web link opens, a bold name goes to Lookup, a dice number rolls;
/// a followed link's heading scrolls into view.
fn note_text(
    root: &mut SplatRoot,
    host: Host,
    shown: (std::sync::Arc<ContentIndex>, usize),
    editor: Option<AnyElement>,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let column = kit::v_flex().gap(theme::S).pt(theme::S);
    if let Some(editor) = editor {
        return column.child(editor).into_any_element();
    }
    let follow = follow_destination(host, cx);
    // Each host's own id: a table's typed roll and result belong to the reader that asked
    // (`roll_table::roll_state`), so Lookup never shows World's.
    let name = match host {
        Host::World => "world-text",
        Host::Lookup => "lookup-text",
    };
    let (index, at) = shown;
    let jump = host.jump(root);
    let visit = (jump.campaign, index.items[at].entry.id, jump.passage);
    let request = match std::mem::take(&mut jump.destination) {
        DestinationState::Asked(owner, target @ crate::world::Passage::Excerpt(..))
            if owner == visit =>
        {
            Some(target)
        }
        _ => None,
    };
    column
        .child(NoteSections {
            id: name.into(),
            index,
            at,
            scroll: scroll.clone(),
            on_note: std::rc::Rc::new(follow),
            host: NoteHost::Pane {
                landing: jump.asked.landing().clone(),
                find: jump.find.clone(),
                visit,
                request,
            },
        })
        .into_any_element()
}

/// The acts under a roll table in note `id`'s words, which the host's reader takes
/// (`world::Reader::press_table`): `Add to roll tables` and `Add to Log`.
fn table_acts(host: Host, id: Uuid, cx: &mut Context<SplatRoot>) -> OnTable {
    std::rc::Rc::new(cx.listener(
        move |root: &mut SplatRoot, act: &crate::roll_table::TableAct, _, cx| {
            if let Some((campaign, index)) = super::world(root)
                && let Some(position) = index.position(id)
                && let Some(nav) = host.reader(root).press_table(
                    act.clone(),
                    &index.items[position],
                    &index,
                    Some(&campaign),
                )
            {
                host.take_nav(root, nav, &index);
            }
            cx.notify();
        },
    ))
}

/// A handler of a press under a roll table.
pub(crate) type OnTable =
    std::rc::Rc<dyn Fn(&crate::roll_table::TableAct, &mut Window, &mut gpui::App)>;

/// A pane navigates to headings and searches. A pinned note follows names through its tile.
enum NoteHost {
    Pane {
        landing: kit::markdown::Landing,
        find: kit::FindHandle,
        visit: Reading,
        request: Option<crate::world::Passage>,
    },
    Tile {
        find: kit::FindHandle,
        on_named: crate::gui::pages::reader::entry::OnNamed,
    },
}

/// A read-only note or pinned copy shows one document of all its sections,
/// each under its heading (where a followed link's jump lands), with its dice, roll tables and
/// note links. One document has one placement and one Tab order, so a note of many sections
/// builds only the rows near the view. Its words are made once for each version of the note
/// (`Item::revision`) and given to the document as one shared string, so a quiet frame makes no
/// text and compares none. Each reader has its own id so its table rolls stay with it.
#[derive(IntoElement)]
struct NoteSections {
    id: gpui::ElementId,
    index: std::sync::Arc<ContentIndex>,
    at: usize,
    scroll: gpui::ScrollHandle,
    on_note: crate::gui::pages::reader::entry::OnNote,
    host: NoteHost,
}

/// The read-only note in a pin keeps its folds and roll tables. It has no write or log action.
pub(crate) fn pinned_note(
    id: gpui::ElementId,
    index: Arc<ContentIndex>,
    at: usize,
    scroll: &gpui::ScrollHandle,
    find: &kit::FindHandle,
    on_note: crate::gui::pages::reader::entry::OnNote,
    on_named: crate::gui::pages::reader::entry::OnNamed,
) -> AnyElement {
    NoteSections {
        id,
        index,
        at,
        scroll: scroll.clone(),
        on_note,
        host: NoteHost::Tile {
            on_named,
            find: find.clone(),
        },
    }
    .into_any_element()
}

/// The reader removes storage sections and redraws heading text. Each
/// section body is copied intact, so its byte offset is sufficient to
/// locate an excerpt even if several sections have the same heading.
struct ReadNote {
    words: SharedString,
    snapshot: Snapshot,
    sections: Vec<(std::ops::Range<usize>, usize)>,
    excerpt: Option<(Reading, Result<kit::markdown::Excerpt, String>)>,
    hidden: Option<(u64, kit::markdown::HiddenSections)>,
}

impl ReadNote {
    fn new(item: &Item) -> Self {
        #[cfg(test)]
        crate::library::view::entry_work(crate::library::view::EntryWork::Text);
        let mut words = String::new();
        let mut sections = Vec::new();
        let body = &item.entry.body;
        for section in crate::library::presentation::reading_sections(body, &item.entry.name) {
            kit::markdown::push_section(&mut words, &section.title, section.body);
            // reading_sections returns slices of this body. An empty
            // section carries no source text and cannot supply a passage.
            if !section.body.is_empty()
                && let Some(start) =
                    (section.body.as_ptr() as usize).checked_sub(body.as_ptr() as usize)
                && let Some(end) = start
                    .checked_add(section.body.len())
                    .filter(|&end| end <= body.len())
                && let Some(at) = words.len().checked_sub(section.body.len())
            {
                sections.push((start..end, at));
            }
        }
        let words: SharedString = words.into();
        let snapshot = splat_content_ui::note_editor::history::Versions::new().snapshot(&words);
        snapshot.folds.update(|folds| folds.follow(&snapshot));
        Self {
            words,
            snapshot,
            sections,
            excerpt: None,
            hidden: None,
        }
    }

    fn excerpt(
        &mut self,
        host: &NoteHost,
        item: &Item,
        scroll: &gpui::ScrollHandle,
    ) -> Option<Result<kit::markdown::Excerpt, String>> {
        let NoteHost::Pane { visit, request, .. } = host else {
            return None;
        };
        if let Some(target @ crate::world::Passage::Excerpt(source, term)) = request {
            let excerpt = source.range(&item.entry.body).and_then(|bytes| {
                let (section, at) = self.sections.iter().find(|(section, _)| {
                    section.start <= bytes.start && bytes.end <= section.end
                })?;
                let range = at + (bytes.start - section.start)..at + (bytes.end - section.start);
                let range = match term {
                    Some(term) => crate::world::Passage::match_bytes(&self.words, range, term),
                    None => range,
                };
                Some(kit::markdown::Excerpt::new(item.entry.id, range, scroll))
            });
            self.excerpt = Some((*visit, excerpt.ok_or_else(|| target.missing())));
        }
        if self
            .excerpt
            .as_ref()
            .is_some_and(|(owner, _)| owner != visit)
        {
            self.excerpt = None;
        }
        self.excerpt.as_ref().map(|(_, result)| result.clone())
    }

    fn folds(&mut self) -> kit::markdown::HeadingFolds {
        let hidden = self.snapshot.folds.read(|folds| {
            let revision = folds.revision();
            if let Some((seen, hidden)) = &self.hidden
                && *seen == revision
            {
                return hidden.clone();
            }
            let hidden = kit::markdown::hidden_sections(folds, &(0..self.words.len()), None);
            self.hidden = Some((revision, hidden.clone()));
            hidden
        });
        kit::markdown::HeadingFolds::reader(self.snapshot.clone(), hidden)
    }
}

impl RenderOnce for NoteSections {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let Self {
            id,
            index,
            at,
            scroll,
            on_note,
            host,
        } = self;
        let Some(item) = index.items.get(at) else {
            return div().into_any_element();
        };
        let kept = window.use_keyed_state(
            crate::gui::pages::reader::entry::parts::child(&id, "words"),
            cx,
            |_, _| None::<(crate::design::memo::Revision, ReadNote)>,
        );
        let (words, folds, excerpt) = kept.update(cx, |kept, _| {
            let revision = item.revision();
            let (_, note) = match kept {
                Some(entry) if entry.0 == revision => entry,
                cache => cache.insert((revision, ReadNote::new(item))),
            };
            (
                note.words.clone(),
                note.folds(),
                note.excerpt(&host, item, &scroll),
            )
        });
        let (excerpt, warning) = match excerpt {
            Some(Ok(excerpt)) => (Some(excerpt), None),
            Some(Err(warning)) => (
                None,
                Some(kit::Message::new(kit::Tone::Warning, warning).small()),
            ),
            None => (None, None),
        };
        // A note with no sections (only its title) draws no document: no reader of it is painted.
        if words.is_empty() {
            return div().children(warning).into_any_element();
        }
        let markdown = kit::Markdown::new(id, words)
            .read_note()
            .entry(item.entry.name.clone())
            .spelling(Default::default())
            .heading_folds(folds)
            .document(crate::lookup::NoteFile::of(&item.entry))
            .jump_in(&scroll)
            .on_note(move |note, window, cx| on_note(note, window, cx));
        match host {
            NoteHost::Pane { landing, find, .. } => {
                let markdown = markdown
                    .sections(kit::markdown::SectionLook::Note, false)
                    .lands(&landing)
                    .excerpt(excerpt.as_ref())
                    .find(&find);
                if let Some(warning) = warning {
                    kit::v_flex()
                        .child(warning)
                        .child(markdown)
                        .into_any_element()
                } else {
                    markdown.into_any_element()
                }
            }
            NoteHost::Tile { on_named, find } => kit::TileProse::show(
                markdown
                    .find(&find)
                    .sections(kit::markdown::SectionLook::Note, true)
                    .on_named(move |words, window, cx| on_named(words, window, cx)),
            ),
        }
    }
}

/// A plain note's properties, above its text as Obsidian shows them: a closed `Properties`
/// section, each property a fact line. Its open state is the note's (its id is in the section's).
fn properties(host: Host, item: &Item) -> Option<AnyElement> {
    let properties = item.properties()?.clone();
    Some(
        div()
            .pb(theme::S)
            .max_w(theme::READER_MEASURE)
            .child(
                kit::QuietSection::new(
                    host.id(format!("world-properties-{}", item.entry.id)),
                    "Properties",
                )
                .children_when_open(move |_, _| {
                    properties
                        .rows()
                        .iter()
                        .map(|(name, values)| kit::fact::fact_line(name, values).into_any_element())
                        .collect()
                }),
            )
            .into_any_element(),
    )
}

/// A window of source notes, rebuilt on a change of selection, index or page only.
/// One page bounds each section separately so a large town never hides recent play.
struct Connections {
    id: Uuid,
    generation: u64,

    wide: bool,
    all: crate::world::related::RelatedFacts,
    visible: crate::world::related::RelatedFacts,
    start: ConnectionPages,
    size: usize,
    lengths: ConnectionPages,
    lines: usize,
}

impl Connections {
    fn size(height: gpui::Pixels) -> usize {
        // Allow for the heading and page controls. A short window can still scroll.
        ((height - theme::XXL * 6.0) / theme::Density::Read.control())
            .floor()
            .max(24.0) as usize
    }

    fn new(item: &Item, index: &ContentIndex, size: usize, start: ConnectionPages) -> Self {
        let mut all = crate::world::related::related_facts(item, index);
        // Omit only repeated kinds. A summary or the resident's location is useful.
        let compact = |pages: &mut [crate::world::related::PageFacts]| {
            if let Some(first) = pages.first()
                && pages.len() > 1
                && pages.iter().all(|page| {
                    let item = &index.items[page.position];
                    page.detail == first.detail
                        && item.summary().is_empty()
                        && page.detail
                            == crate::world::type_label(&crate::world::world_type(&item.entry))
                })
            {
                for page in pages {
                    page.detail.clear();
                }
            }
        };
        compact(&mut all.here);
        compact(&mut all.residents);
        compact(&mut all.linked);
        for (_, pages) in &mut all.members {
            compact(pages);
        }
        let mut lengths = ConnectionPages::default();
        let mut lines = all.recent.len();
        for section in Connection::ALL {
            let length = match section {
                Connection::Linked => all.linked.len(),
                Connection::Relationships => all.relationships.len(),
                Connection::Here => all.here.len(),
                Connection::Residents => all.residents.len(),
                Connection::Members => all.members.iter().map(|(_, pages)| pages.len()).sum(),
                Connection::History => all.history.len(),
                Connection::From => all.from.iter().map(|group| group.pages.len()).sum(),
                Connection::Also => all.also.len(),
            };
            lengths[section] = length;
            lines += length;
        }
        let mut view = Self {
            id: item.entry.id,
            generation: index.generation(),
            wide: item
                .lines
                .iter()
                .any(|line| line.kind == crate::world::lines::Kind::Row),
            all,
            visible: Default::default(),
            start,
            size,
            lengths,
            lines,
        };
        view.show(start);
        view
    }

    fn show(&mut self, mut start: ConnectionPages) {
        let size = self.size;
        for section in Connection::ALL {
            let last = self.lengths[section].saturating_sub(1);
            start[section] = start[section].min(last) / size * size;
        }
        self.start = start;
        let slice = |section: Connection, offset: usize, len: usize| {
            let first = start[section];
            first.saturating_sub(offset).min(len)..(first + size).saturating_sub(offset).min(len)
        };
        let all = &self.all;
        let mut visible = crate::world::related::RelatedFacts {
            linked: all.linked[slice(Connection::Linked, 0, all.linked.len())].to_vec(),
            relationships: all.relationships
                [slice(Connection::Relationships, 0, all.relationships.len())]
            .to_vec(),
            here: all.here[slice(Connection::Here, 0, all.here.len())].to_vec(),
            residents: all.residents[slice(Connection::Residents, 0, all.residents.len())].to_vec(),
            history: all.history[slice(Connection::History, 0, all.history.len())].to_vec(),
            also: all.also[slice(Connection::Also, 0, all.also.len())].to_vec(),
            recent: all.recent.clone(),
            ..Default::default()
        };
        let mut offset = 0;
        for (title, pages) in &all.members {
            let part = &pages[slice(Connection::Members, offset, pages.len())];
            if !part.is_empty() {
                visible.members.push((title.clone(), part.to_vec()));
            }
            offset += pages.len();
        }
        offset = 0;
        for group in &all.from {
            let part = &group.pages[slice(Connection::From, offset, group.pages.len())];
            if !part.is_empty() {
                visible.from.push(crate::world::related::FromGroup {
                    title: group.title.clone(),
                    mentions: group.mentions,
                    count: group.count,
                    open: group.open,
                    pages: part.to_vec(),
                });
            }
            offset += group.pages.len();
        }
        self.visible = visible;
    }
}

fn connection_view<'a>(
    root: &'a mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
) -> &'a mut Connections {
    let id = item.entry.id;
    let requested = (host == Host::World).then_some(root.app.world_page.connection_start);
    let jump = host.jump(root);
    let size = jump.connection_size.max(24);
    let cache = &mut jump.connections;
    let start = requested.unwrap_or_else(|| {
        cache
            .as_ref()
            .filter(|view| view.id == id)
            .map(|view| view.start)
            .unwrap_or_default()
    });
    if cache
        .as_ref()
        .is_some_and(|view| view.id != id || view.generation != index.generation())
    {
        *cache = None;
    }
    let view = cache.get_or_insert_with(|| Connections::new(item, index, size, start));
    if view.size != size || view.start != start {
        view.size = size;
        view.show(start);
    }
    view
}

/// Keep the note's tasks in its own pane, even when Connections is hidden.
/// The editable text already shows the questions. Expand only to act on them.
fn note_questions(
    page: &crate::world::page::WorldPage,
    index: &ContentIndex,
    at: usize,
    focus: &mut bool,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::QuietSection> {
    let questions = page.checks()?.questions.on(at);
    if questions.is_empty() {
        return None;
    }
    let mut section = kit::QuietSection::new(
        (
            "world-note-questions",
            index.items[at].entry.id.as_u128() as u64,
        ),
        format!("Answer questions ({})", questions.len()),
    );
    for (row, question) in questions.iter().take(8).enumerate() {
        let id = index.items[at].entry.id;
        let words = kit::Link::new(("world-note-question", row), question.words.clone())
            .wrap()
            .on_click(on_item(
                cx,
                Host::World,
                id,
                go_excerpt(id, question.source),
            ));
        section = section.child(super::panes::question_row(
            page, index, question, row, words, focus, cx,
        ));
    }
    if questions.len() > 8 || page.answer().is_some() {
        section = section.child(kit::button::line([kit::Button::quiet(
            "world-see-questions",
            "All questions",
        )
        .on_click(kit::clicked(cx, |root| {
            root.app
                .world_page
                .press_check_row(crate::world::page::View::Questions)
        }))]));
    }
    Some(section.default_open(page.answering_from_note()))
}

/// A short list is easier to read under the note than in a nearly empty column.
pub(super) fn needs_column(root: &mut SplatRoot, item: &Item, index: &ContentIndex) -> bool {
    let lines = connection_view(root, Host::World, item, index).lines;
    lines >= 4
        || ((item.entry.kind == "world" || item.is_world_note())
            && root.app.sessions.open_threads(index).is_some())
}

/// Decide before allocating the side column. Share the reader’s bounded cache,
/// including when Directory or a hidden column leaves the note on its own.
pub(super) fn has_connections(root: &mut SplatRoot, item: &Item, index: &ContentIndex) -> bool {
    let view = connection_view(root, Host::World, item, index);
    if view.lines > 0 || crate::world::model::accepts_members(item, index) {
        return true;
    }
    let id = item.entry.id;
    if item.entry.kind != "world" && !item.is_world_note() {
        return false;
    }
    root.app.sessions.open_threads(index).is_some()
        || root
            .app
            .campaigns
            .active_id()
            .is_some_and(|campaign| root.pages.world.threads.has_draft(campaign, id))
}

fn connection_heading(first: bool, cx: &mut Context<SplatRoot>) -> gpui::Div {
    kit::h_flex()
        .gap(theme::S)
        .when(!first, |row| row.pt(theme::L))
        .child(kit::heading(kit::Heading::Panel("Connections"), true).pb(px(0.0)))
        .child(
            kit::Button::quiet("world-hide-connections", "Hide")
                .name("Hide connections")
                .density(theme::Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.pages.world.hide_connections = true
                })),
        )
}

pub(super) fn connections(
    root: &mut SplatRoot,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::v_flex()
        .w_full()
        .child(connection_heading(true, cx))
        .child(kit::rule())
        .child(related(root, Host::World, item, index, cx))
        .into_any_element()
}

fn related(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let view = connection_view(root, host, item, index);
    let facts = view.visible.clone();
    let (start, size, lengths) = (view.start, view.size, view.lengths);
    if host == Host::World {
        root.app.world_page.connection_start = start;
    }
    let mut column = kit::v_flex().max_w(theme::READER_MEASURE);
    if host == Host::World
        && !root.pages.world.separate_connections
        && has_connections(root, item, index)
    {
        column = column.child(connection_heading(false, cx));
    }
    let controls = |section: Connection, cx: &Context<SplatRoot>| {
        let total = lengths[section];
        if total <= size {
            return None;
        }
        let first = start[section];
        let end = (first + size).min(total);
        Some(
            kit::Pager::new(
                host.id(gpui::ElementId::Name(format!("world-{section:?}").into())),
                first.checked_sub(size),
                (end < total).then_some(end),
            )
            .count(format!("{}–{end} of {total}", first + 1))
            .on_turn(kit::on_edit(cx, move |root, &next| {
                if let Some(view) = &mut host.jump(root).connections
                    && view.id == id
                    && view.start[section] == first
                    && view.size == size
                    && next < view.lengths[section]
                {
                    let mut start = view.start;
                    start[section] = next;
                    view.show(start);
                    if host == Host::World {
                        root.app.world_page.connection_start = start;
                    }
                }
            }))
            .pl(theme::S),
        )
    };
    let page_row = |cx: &mut Context<SplatRoot>,
                    group: &'static str,
                    page: crate::world::related::PageFacts| {
        let at = page.position;
        kit::v_flex()
            .child(
                kit::Link::object(
                    host.id((group, at)),
                    page.name,
                    index.destination_of(index.items[at].entry.id),
                )
                .wrap()
                .on_click(on_item(cx, host, id, go(index.items[at].entry.id))),
            )
            .when(!page.detail.is_empty(), |row| {
                row.child(kit::secondary_text(page.detail))
            })
    };
    for (section, heading, group, pages) in [
        (
            Connection::Relationships,
            "Relationships",
            "world-relationship",
            facts.relationships,
        ),
        (
            Connection::Linked,
            "Linked notes",
            "world-linked",
            facts.linked,
        ),
        (Connection::Here, "Here", "world-here", facts.here),
        (
            Connection::Residents,
            "Residents",
            "world-resident",
            facts.residents,
        ),
    ] {
        if !pages.is_empty() {
            column = column
                .child(kit::group_heading(heading, 0, false))
                .children(controls(section, cx));
            for page in pages {
                column = column.child(page_row(cx, group, page));
            }
        }
    }
    let can_add_member = crate::world::model::accepts_members(item, index);
    if can_add_member || !facts.members.is_empty() {
        column = column
            .child(kit::group_heading("Members", 0, false))
            .when(can_add_member, |column| {
                column.child(relationships::add_member(host, id, cx))
            })
            .children(controls(Connection::Members, cx));
        for (title, pages) in facts.members {
            if let Some(title) = title {
                column = column.child(kit::group_heading(&title, pages.len(), false));
            }
            for page in pages {
                column = column.child(page_row(cx, "world-member", page));
            }
        }
    }
    if (item.entry.kind == "world" || item.is_world_note())
        && let Some(threads) = super::threads::render(root, host, item, index, cx)
    {
        column = column.child(threads);
    }
    if !facts.recent.is_empty() {
        let heading = if root.app.lookup.updating_index() {
            "Recent play · Updating…"
        } else {
            "Recent play"
        };
        column = column.child(kit::group_heading(heading, 0, false));
        for (at, line) in facts.recent.into_iter().enumerate() {
            let to = index.items[line.source].entry.id;
            column = column
                .child(
                    kit::Link::object(
                        host.id(("world-play", at)),
                        line.name,
                        index.destination_of(to),
                    )
                    .wrap()
                    .on_click(on_item(
                        cx,
                        host,
                        id,
                        go_excerpt(to, line.origin),
                    )),
                )
                .child(kit::body_text(line.words).pb(theme::S));
        }
    }
    if !facts.history.is_empty() {
        column = column
            .child(kit::group_heading("History", 0, false))
            .children(controls(Connection::History, cx));
        for (date, page) in facts.history {
            column = column.child(
                kit::flex_row()
                    .items_start()
                    .gap(theme::S)
                    .child(
                        div()
                            .w(px(120.0))
                            .flex_none()
                            .pt(theme::XS)
                            .child(kit::secondary_text(date.unwrap_or_default())),
                    )
                    .child(page_row(cx, "world-history", page)),
            );
        }
    }
    if !facts.from.is_empty() || !facts.also.is_empty() {
        column = column
            .child(kit::group_heading("From other notes", 0, false))
            .children(controls(Connection::From, cx));
    }
    for group in facts.from {
        let mentions = group.mentions;
        let kind = if mentions { "Mentions" } else { "Backlinks" };
        let mut section = kit::QuietSection::new(
            host.id(format!("world-from-{id}-{kind}-{}", group.title)),
            format!("{kind} · {} {}", group.title, group.count),
        );
        for (source, name, lines) in group.pages {
            let from = &index.items[source];
            let to = from.entry.id;
            let key = (mentions, to);
            let editable = crate::world::edit::editable_text(from, index);
            let generation = index.generation();
            let expanded = host.jump(root).visit(id).excerpts.get(&key).copied();
            let total = lines.len();
            let first = expanded.unwrap_or(0).min(total.saturating_sub(1)) / size * size;
            let end = (first + if expanded.is_some() { size } else { 3 }).min(total);
            section = section.child(
                kit::Link::object(
                    host.id(format!("world-from-page-{kind}-{source}")),
                    name,
                    index.destination_of(to),
                )
                .wrap()
                .on_click(on_item(cx, host, id, go(to))),
            );
            for line in &lines[first..end] {
                let origin = line.source;
                section = section.child(
                    kit::Link::object(
                        host.id(format!("world-from-line-{kind}-{source}-{}", origin.number)),
                        format!("{}{}", line.label, line.text),
                        index.destination_of(to),
                    )
                    .small()
                    .wrap()
                    .on_click(on_item(cx, host, id, go_excerpt(to, origin))),
                );
                if mentions && editable {
                    section = section.child(kit::button::line([kit::Button::quiet(
                        host.id(format!("world-link-mention-{source}-{}", origin.number)),
                        "Link mention",
                    )
                    .density(theme::Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        super::link_mention(root, host, to, id, origin, generation, cx);
                    }))]));
                }
            }
            if total > 3 {
                let label = if expanded.is_some() {
                    "Show fewer excerpts".to_owned()
                } else {
                    format!("Show all {total} excerpts")
                };
                section = section.child(kit::button::line([kit::Button::quiet(
                    host.id(format!("world-expand-{kind}-{source}")),
                    label,
                )
                .density(theme::Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    if let Some(view) = &mut host.jump(root).connections
                        && view.id == id
                        && view.generation == generation
                    {
                        let pages = &mut host.jump(root).visit(id).excerpts;
                        if pages.remove(&key).is_none() {
                            pages.insert(key, 0);
                        }
                    }
                }))]));
            }
            if expanded.is_some() && total > size {
                section = section.child(
                    kit::Pager::new(
                        host.id(format!("world-excerpts-{kind}-{source}")),
                        first.checked_sub(size),
                        (end < total).then_some(end),
                    )
                    .count(format!("{}–{end} of {total}", first + 1))
                    .on_turn(kit::on_edit(cx, move |root, &next| {
                        if let Some(view) = &mut host.jump(root).connections
                            && view.id == id
                            && view.generation == generation
                            && let Some(page) = host.jump(root).visit(id).excerpts.get_mut(&key)
                        {
                            *page = next;
                        }
                    })),
                );
            }
        }
        let key = (mentions, group.title);
        let open = *host
            .jump(root)
            .visit(id)
            .groups
            .entry(key.clone())
            .or_insert(group.open);
        column = column.child(section.open(open).on_toggle(kit::on_edit(
            cx,
            move |root, &open| {
                host.jump(root).visit(id).groups.insert(key.clone(), open);
            },
        )));
    }
    if !facts.also.is_empty() {
        column = column.children(controls(Connection::Also, cx));
        for (backlink, label) in [(true, "Also linked from"), (false, "Also mentioned in")] {
            let mut sources = facts
                .also
                .iter()
                .filter(|(_, _, linked)| *linked == backlink)
                .peekable();
            if sources.peek().is_none() {
                continue;
            }
            let mut line = kit::wrapping_row()
                .gap_x(theme::S)
                .child(kit::secondary_text(label));
            for (source, name, _) in sources {
                let to = index.items[*source].entry.id;
                line = line.child(
                    kit::Link::object(
                        host.id(("world-also", *source)),
                        name.clone(),
                        index.destination_of(to),
                    )
                    .wrap()
                    .on_click(on_item(cx, host, id, go(to))),
                );
            }
            column = column.child(line);
        }
    }
    column.into_any_element()
}

/// The built-in types or one of the DM's own. Confirm the old and new
/// types before writing, even when the choice came from a text field.
fn make_type(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let plain = item.is_world_note();
    let current = crate::world::world_type(&item.entry);
    let other = crate::world::WorldType::from_words(host.reader(root).other_type());
    let show_other = !other.is_none() && other != current;
    let make = |cx: &mut Context<SplatRoot>,
                key: &str,
                label: String,
                kind: crate::world::WorldType| {
        let key: SharedString = format!("world-make-{key}").into();
        let previous = current.clone();
        let new_type = crate::world::type_label(&kind);
        let preview = if plain {
            format!("Give this note the type “{new_type}”?")
        } else {
            format!(
                "Change type from “{}” to “{new_type}”?",
                crate::world::type_label(&previous)
            )
        };
        kit::MenuButton::new(
            host.id(gpui::ElementId::Name(key.clone())),
            kit::Button::quiet(
                host.id(gpui::ElementId::NamedInteger(key, id.as_u128() as u64)),
                format!("{label}…"),
            )
            .density(theme::Density::Read),
        )
        .heading(preview)
        .item(
            kit::MenuItem::new(if plain {
                "Keep plain note"
            } else {
                "Keep current type"
            })
            .on_click(|_, _, _| {}),
        )
        .item(
            kit::MenuItem::new(label)
                .rule_before()
                .on_click(on_item::<gpui::ClickEvent>(
                    cx,
                    host,
                    id,
                    move |reader, item, index, campaign| {
                        if !crate::world::edit::editable_text(item, index)
                            || previous != crate::world::world_type(&item.entry)
                            || plain != item.is_world_note()
                        {
                            reader.text_refused("The note changed. Choose the type again.".into());
                            return None;
                        }
                        reader.make_type(campaign, item, &kind)
                    },
                )),
        )
    };
    let mut section = kit::QuietSection::new(
        host.id(("world-make-type", id.as_u128() as u64)),
        if plain { "Give this note a type" } else { "Change type" },
    )
    .child(kit::help(if plain {
        crate::world::TYPE_HELP
    } else {
        "The new type changes which fields you see. Your text, file and existing values stay in place."
    }))
    .child(
        kit::wrapping_row().gap(theme::S).children(
            crate::world::BUILTINS
                .iter()
                .filter(|entry| entry.key != current.as_str())
                .map(|entry| make(cx, entry.key, format!("Make {}", entry.label), entry.kind())),
        ),
    )
    .child(
        div().max_w(theme::FORM_WIDTH).child(kit::field(
            "Another type",
            Some("A word of your own, such as faction.".into()),
            None,
            kit::TextField::new(
                host.id(("world-other-type", id.as_u128() as u64)),
                host.reader(root).other_type().to_owned(),
            )
            .name("Another type")
            .on_enter(on_key(cx, move |_, _, _, window, cx| {
                if show_other {
                    kit::menu::open_popup(host.id("world-make-other"), window, cx);
                }
            }))
            .on_change(on_words(cx, move |root, words| {
                host.reader(root).set_other_type(words);
            })),
        )),
    );
    if show_other {
        section = section.child(make(cx, "other", format!("Make {}", other.as_str()), other));
    }
    if plain {
        section = section.child(
            kit::QuietSection::new(
                host.id(("world-type-storage", id.as_u128() as u64)),
                "Technical details",
            )
            .child(kit::help(crate::world::TYPE_STORAGE)),
        );
    }
    div().pt(theme::M).child(section).into_any_element()
}

#[allow(dead_code, reason = "the colour a value takes, for a check")]
fn value_color(value: &ValueShown) -> Hsla {
    let c = theme::colors();
    match value {
        ValueShown::NotRead | ValueShown::Missing(_) | ValueShown::PlaceChoices(_) => {
            c.result.warning
        }
        ValueShown::NotSet => c.muted,
        _ => c.text,
    }
}

#[cfg(test)]
mod both_readers {
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use crate::gui::kit::probe;
    use crate::gui::pages::lookup::tests::world_entry;

    /// The `id:` targets drawn both left of Lookup's column (World's reader) and in it.
    fn in_both(shell: &mut Shell) -> Vec<String> {
        let edge = shell
            .expect_bounds("Resize Lookup column", "Lookup is open beside the page")
            .left();
        let mut twice: Vec<String> = probe::names()
            .into_iter()
            .filter(|name| name.starts_with("id:"))
            .filter(|name| {
                let all = probe::find_all(name);
                all.iter().any(|b| b.right() <= edge) && all.iter().any(|b| b.left() >= edge)
            })
            .collect();
        twice.sort();
        twice.dedup();
        twice
    }

    /// World's reader and Lookup's, open on the same note at once, never share an element id:
    /// a field, an editor or a roll table keyed by its id would show the other reader's words
    /// (as Lookup once showed World's roll result), and the harness would find the wrong one.
    #[test]
    fn no_id_is_in_both_readers() {
        let mut shell = Shell::new("world-lookup-ids", Seed::Campaign);
        shell.expect_index();
        let rook = world_entry(&mut shell, "NPCs/Rook Ambry.md", "Rook Ambry", "npc", "");
        shell.reload_index(Some(rook));
        shell.update(|root, _, cx| root.show_page(crate::Page::World, cx));
        shell.click(&format!("id:world-note-{}", rook.as_u128() as u64));
        shell.press("ctrl-k");
        shell.type_text("Rook Ambry");
        // The Log and Status fields open in both readers (the page's first).
        for act in ["Add to Log", "Change Status"] {
            let places = probe::find_all(act);
            assert_eq!(places.len(), 2, "{act} shows in both readers");
            for place in places {
                shell.click_at(place.center());
            }
            let fields = if act == "Add to Log" {
                "Log line for Rook Ambry"
            } else {
                "Status"
            };
            assert_eq!(
                probe::find_all(fields).len(),
                2,
                "{fields} is open in both readers"
            );
            let twice = in_both(&mut shell);
            assert!(twice.is_empty(), "ids in both readers: {twice:?}");
        }
    }
}
