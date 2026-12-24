//! The one entry reader: the Library, Lookup, the run's side panel and
//! campaign entries call [`EntryView`], so an entry looks the same everywhere.
use crate::state_context::StateContext;
pub(crate) mod combat;
mod details;
pub mod parts;
mod stat_block;
mod text;
pub use text::EntryText;

use crate::design::memo::{Memo, Revision};
use crate::design::reader::human_label;
use crate::gui::kit;
use crate::gui::kit::{event_handler, markdown::FOCUSED};
use crate::gui::pages::party::Member;
use crate::gui::theme::{L, M, READER_MEASURE, S, Type, XL, XXL, colors};
use crate::library::spells::{Resolved, SpellTile};
use crate::library::view::{Links, RunValues};
use crate::library::{class, presentation};
use crate::lookup::{ContentIndex, Folder, Item, NoteFile, card::Destination};
use crate::markdown_view::LinkTarget;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, IntoElement, ObjectFit, ParentElement, Pixels,
    RenderOnce, ScrollHandle, SharedString, Styled, StyledImage, Window, div, img, prelude::*,
};
use splat::content::{Entry, Reference};
use splat_party::party::fetch_age;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub use crate::gui::kit::markdown::OnNote;
type OnOpen = Rc<dyn Fn(&EntryLink, &mut Window, &mut App)>;
pub type OnNamed = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnFixLine = Rc<dyn Fn(&usize, &mut Window, &mut App)>;
type Resolve = Rc<dyn Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination>>;

#[derive(Clone, Debug, PartialEq)]
pub struct EntryLink {
    pub id: uuid::Uuid,
    pub path: String,
    pub owner: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Source {
    pub path: String,
    pub owner: String,
    pub folder: Option<Folder>,
}

impl Source {
    fn is_builtin(&self) -> bool {
        self.folder == Some(Folder::Builtin)
    }

    pub fn of_item(index: &ContentIndex, at: usize) -> Self {
        let item = &index.items[at];
        Self {
            path: item.entry.path.clone(),
            owner: item.owner.clone(),
            folder: Some(index.items[at].folder),
        }
    }
}

#[derive(IntoElement)]
pub struct EntryView {
    id: ElementId,
    words: (Revision, Revision),
    make: Option<Box<dyn FnOnce() -> EntryText>>,
    links: Arc<dyn Links>,
    values: Option<RunValues>,
    combat: Option<combat::Card>,
    /// The present numbers of a party member, in place of those that the note holds.
    member: Option<Member>,
    related: Option<AnyElement>,
    on_open: Option<OnOpen>,
    on_fix_line: Option<OnFixLine>,
    on_note: Option<OnNote>,
    on_own_note: Option<OnNamed>,
    on_named: Option<OnNamed>,
    destinations: Option<Resolve>,
    jump: Option<ScrollHandle>,
    landing: Option<kit::markdown::Landing>,
    find: Option<kit::FindHandle>,
    /// Where the columns of a stat block stand in the page.
    columns: kit::ColumnsTop,
    layout: Layout,
    text: Option<AnyElement>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Reader,
    Editor,
    Tile(kit::ProseSize),
    Library,
}

impl Layout {
    fn tile(self) -> bool {
        matches!(self, Self::Tile(_))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum LibraryWidth {
    Pair,
    Triple,
    Full,
}

impl LibraryWidth {
    pub(crate) fn pair() -> Pixels {
        READER_MEASURE * 2. + XL + crate::gui::theme::SCROLL_BAR_WIDTH
    }

    fn triple() -> Pixels {
        Self::pair() + XL + READER_MEASURE
    }

    pub(crate) fn limit(self) -> Option<Pixels> {
        match self {
            Self::Pair => Some(Self::pair()),
            Self::Triple => Some(Self::triple()),
            Self::Full => None,
        }
    }
}

/// The words of an encounter or a group, from `Encounters::roster_words`.
pub type RosterWords = (Arc<str>, Revision);

pub(crate) fn pinned(
    tile: &str,
    index: Arc<ContentIndex>,
    at: usize,
    (scroll, find): (&ScrollHandle, &kit::FindHandle),
    follow: OnNote,
    bold: OnNamed,
    (member, roster, size): (Option<Member>, Option<RosterWords>, kit::ProseSize),
) -> AnyElement {
    let item = &index.items[at];
    if item.is_note() {
        let id = ElementId::Name(format!("screen-{tile}-text").into());
        return crate::gui::pages::world::reader::pinned_note(
            id,
            index,
            at,
            (scroll, find),
            follow,
            (bold, size),
        );
    }
    let id = ElementId::Name(format!("screen-{tile}-entry-{}", item.entry.id).into());
    let mut view = EntryView::of_item(id, index, at, roster)
        .jump_in(scroll)
        .find(find);
    view = view.member(member);
    view.layout = Layout::Tile(size);
    view.on_note = Some(follow);
    view.on_named = Some(bold);
    view.into_any_element()
}

impl EntryView {
    pub fn new(
        id: impl Into<ElementId>,
        words: (Revision, Revision),
        make: impl FnOnce() -> EntryText + 'static,
        links: Arc<dyn Links>,
    ) -> Self {
        Self {
            id: id.into(),
            words,
            make: Some(Box::new(make)),
            links,
            values: None,
            combat: None,
            member: None,
            related: None,
            on_open: None,
            on_fix_line: None,
            on_note: None,
            on_own_note: None,
            on_named: None,
            destinations: None,
            jump: None,
            landing: None,
            find: None,
            columns: kit::ColumnsTop::default(),
            layout: Layout::Reader,
            text: None,
        }
    }

    pub fn of_item(
        id: impl Into<ElementId>,
        index: Arc<ContentIndex>,
        at: usize,
        roster: Option<RosterWords>,
    ) -> Self {
        let links = index.clone();
        let revision = index.items[at].revision();
        let creatures = roster.as_ref().map_or(revision, |(_, revision)| *revision);
        let make = move || {
            let entry = &index.items[at].entry;
            let reading = index.items[at].reading().cloned();
            let source = Source::of_item(&index, at);
            let body = roster.as_ref().map_or(&*entry.body, |(words, _)| words);
            EntryText::read(&entry.name, Some(entry), reading, body, source)
        };
        Self::new(id, (revision, creatures), make, links)
    }

    #[cfg(test)]
    pub(crate) fn of_words(
        id: impl Into<ElementId>,
        words: Revision,
        (name, entry, body): (&str, Option<&Entry>, &str),
        source: Source,
        links: Arc<dyn Links>,
    ) -> Self {
        let (name, entry, body) = (name.to_owned(), entry.cloned(), body.to_owned());
        let make = move || EntryText::new(&name, entry.as_ref(), &body, source);
        Self::new(id, (words, words), make, links)
    }

    event_handler!(on_open(&EntryLink));
    event_handler!(on_fix_line(&usize));
    event_handler!(on_note(&Destination));
    event_handler!(on_own_note(&str));

    pub fn library(mut self, columns: &kit::ColumnsTop) -> Self {
        self.layout = Layout::Library;
        self.columns = columns.clone();
        self
    }

    pub(crate) fn combat(mut self, card: combat::Card) -> Self {
        self.combat = Some(card);
        self
    }

    pub fn run(mut self, values: RunValues) -> Self {
        self.values = Some(values);
        self
    }

    pub(crate) fn member(mut self, member: Option<Member>) -> Self {
        self.member = member;
        self
    }

    pub fn text(mut self, text: impl IntoElement) -> Self {
        self.text = Some(text.into_any_element());
        self
    }

    pub fn editor(mut self, editor: impl IntoElement) -> Self {
        self.layout = Layout::Editor;
        self.text(editor)
    }

    pub fn related(mut self, related: impl IntoElement) -> Self {
        self.related = Some(related.into_any_element());
        self
    }

    pub fn destinations(
        mut self,
        resolve: impl Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination> + 'static,
    ) -> Self {
        self.destinations = Some(Rc::new(resolve));
        self
    }

    pub fn jump_in(mut self, handle: &ScrollHandle) -> Self {
        self.jump = Some(handle.clone());
        self
    }

    pub fn lands(mut self, landing: &kit::markdown::Landing) -> Self {
        self.landing = Some(landing.clone());
        self
    }

    pub fn find(mut self, find: &kit::FindHandle) -> Self {
        self.find = Some(find.clone());
        self
    }

    pub(crate) fn render_with(
        self,
        links: &dyn Links,
        room: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, LibraryWidth) {
        let columns = [LibraryWidth::pair(), LibraryWidth::triple()];
        let columns = columns.iter().filter(|width| room >= **width).count();
        self.build(links, 1 + columns, window, cx)
    }

    fn build(
        mut self,
        links: &dyn Links,
        columns: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, LibraryWidth) {
        let make = self.make.take();
        let (library, three) = (self.layout == Layout::Library, columns == 3);
        let (text, width) = window
            .use_keyed_state(
                parts::child(&self.id, if three { "wide" } else { "text" }),
                cx,
                |_, _| Memo::<(Revision, Revision), (Arc<EntryText>, LibraryWidth)>::new(),
            )
            .update(cx, |kept, _| {
                kept.get_or(self.words, || {
                    let mut text = make.expect("an entry view is drawn once")();
                    let width = if library && !text.stat_head {
                        details::library_columns(&mut text.parts, three)
                    } else {
                        LibraryWidth::Pair
                    };
                    (Arc::new(text), width)
                })
                .clone()
            });
        let resolved = match &text.entry {
            Some(entry) if text.stat_head => window
                .use_keyed_state(parts::child(&self.id, "spells"), cx, |_, _| {
                    Memo::<(Revision, Revision, Revision), Arc<Resolved>>::new()
                })
                .update(cx, |kept, _| {
                    let key = (self.words.0, self.words.1, links.revision());
                    kept.get_or(key, || crate::library::spells::resolve(entry, links))
                        .clone()
                }),
            _ => Arc::default(),
        };
        let ctx = host(cx);
        let changes = ctx.as_ref().and_then(crate::rolls::changes);
        let id = parts::child(&self.id, format!("actions-{:?}-{changes:?}", self.words));
        let actions = window.use_keyed_state(id, cx, |_, _| Actions::default());
        let actions = actions.read(cx).clone();
        let keys = window
            .use_keyed_state(parts::child(&self.id, "keyboard"), cx, |_, _| {
                Keys::default()
            })
            .read(cx)
            .clone();
        let (caller, related) = (self.text.take(), self.related.take());
        // The text of a World note has its own Find, and a Replace that counts the matches.
        let find = self.find.clone().filter(|_| caller.is_none());
        let footer = self.find.clone().filter(|_| caller.is_some());
        let mut out = Out {
            view: self,
            text: &text,
            window,
            app: cx,
            keys,
            links,
            ctx,
            items: Vec::new(),
            breaks: Vec::new(),
            headed: false,
            count: 0,
            actions,
        };
        out.flags();
        let flagged = !out.items.is_empty();
        let lead_gap = flagged || !out.view.layout.tile();
        if lead_gap && (caller.is_some() || text.summary.is_some() || !text.stat_head) {
            out.push(kit::gap(L));
        }
        match caller {
            Some(caller) => out.items.push(caller),
            None => out.content(resolved, columns > 1),
        }
        out.items
            .extend(related.map(|related| out.measured(related)));
        // A tile shows who a person is. The file of a note is in Lookup.
        let world = text.entry.as_ref().is_some_and(|e| e.kind == "world");
        if text.entry.is_some() && !(world && out.view.layout.tile()) {
            out.push(kit::gap(L));
            out.push_wide(parts::rule());
            let from = out.items.len();
            out.end_sections();
            let end = kit::v_flex().w_full().children(out.items.split_off(from));
            out.items.push(kit::find::searched(footer.as_ref(), end));
        }
        let body = kit::v_flex()
            .w_full()
            .when(out.view.layout == Layout::Reader, |column| {
                column.max_w(READER_MEASURE)
            })
            .relative()
            .child(kit::markdown::select::body(
                out.view.id,
                text.document.clone(),
            ))
            .children(out.items)
            .child(kit::markdown::select::end());
        (kit::find::searched(find.as_ref(), body), width)
    }
}

impl RenderOnce for EntryView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let links = self.links.clone();
        self.build(&*links, 1, window, cx).0
    }
}

fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<kit::markdown::Host>()
        .map(|host| host.0.clone())
}

type Keys = Rc<std::cell::RefCell<HashMap<String, FocusHandle>>>;
/// The words of each action with their roll numbers, for one version of the entry and one set of
/// a fight's changes.
type Actions = Rc<std::cell::RefCell<HashMap<String, SharedString>>>;

struct Out<'w> {
    view: EntryView,
    text: &'w EntryText,
    window: &'w Window,
    app: &'w App,
    links: &'w dyn Links,
    ctx: Option<StateContext>,
    items: Vec<AnyElement>,
    /// Where a column can end: the item, and whether a section starts there.
    breaks: Vec<(usize, bool)>,
    headed: bool,
    count: usize,
    keys: Keys,
    actions: Actions,
}

struct Keyboard {
    focus: FocusHandle,
    ring: bool,
    reveal: Option<AnyElement>,
}

impl Keyboard {
    fn on<E>(self, element: E, name: &str) -> E
    where
        E: InteractiveElement + ParentElement + Styled + gpui::prelude::FluentBuilder,
    {
        let ring = if self.ring {
            kit::focus::Ring::Border
        } else {
            kit::focus::Ring::None
        };
        kit::focus::tab_stop_due(element, &self.focus, ring, false)
            .children(self.reveal)
            .when(self.ring, |element| {
                kit::target(element, format!("{FOCUSED}{name}"))
            })
    }

    fn button(self, button: kit::Button, name: &str) -> kit::Button {
        let over = div().absolute().top_0().left_0().size_full();
        let over = over.children(self.reveal).when(self.ring, |over| {
            kit::target(over, format!("{FOCUSED}{name}"))
        });
        button.name(name.to_owned()).track(&self.focus).mark(over)
    }
}

impl Out<'_> {
    fn control_focus(&self, name: &str) -> FocusHandle {
        let mut keys = self.keys.borrow_mut();
        let made = || self.app.focus_handle().tab_stop(true);
        keys.entry(name.to_owned()).or_insert_with(made).clone()
    }

    fn keyboard(&self, name: &str) -> Keyboard {
        let focus = self.control_focus(name);
        let ring = focus.is_focused(self.window) && self.window.last_input_was_keyboard();
        let due = kit::focus::due(&focus, self.window, self.app);
        let reveal = (due && self.view.jump.is_some())
            .then(|| kit::reveal::reveal(kit::reveal::Align::Least).into_any_element());
        Keyboard {
            focus,
            ring,
            reveal,
        }
    }

    fn child(&self, name: impl Into<SharedString>) -> ElementId {
        parts::child(&self.view.id, name)
    }

    fn next_id(&mut self, name: &str) -> ElementId {
        self.count += 1;
        self.child(format!("{name}-{}", self.count))
    }

    fn measured(&self, element: impl IntoElement) -> AnyElement {
        if self.view.layout == Layout::Reader {
            return element.into_any_element();
        }
        div()
            .w_full()
            .max_w(READER_MEASURE)
            .child(element)
            .into_any_element()
    }

    fn push(&mut self, element: impl IntoElement) {
        let element = self.measured(element);
        self.items.push(element);
    }

    fn push_wide(&mut self, element: impl IntoElement) {
        if self.view.layout == Layout::Library {
            self.items.push(element.into_any_element());
        } else {
            self.push(element);
        }
    }

    fn columns(&mut self, start: usize, splits: &[usize]) {
        let end = self.items.len();
        let mut parts = self.items.split_off(start).into_iter();
        let mut row = kit::flex_row().flex_wrap().items_start().gap_x(XL);
        let mut from = start;
        for to in splits.iter().copied().chain([end]) {
            let column = kit::v_flex().w(READER_MEASURE).max_w_full().min_w_0();
            row = row.child(column.children(parts.by_ref().take(to - from)));
            from = to;
        }
        self.items.push(row.into_any_element());
    }

    /// A column can end here. A heading keeps the words after it.
    fn break_here(&mut self, section: bool) {
        if section || !self.headed {
            self.breaks.push((self.items.len(), section));
        }
        self.headed = section;
    }

    /// The numbers of a stat block and its words, in two columns.
    fn stat_columns(&mut self, start: usize, words: usize) {
        let ends = std::mem::take(&mut self.breaks).into_iter();
        let ends = ends.filter(|(at, _)| (words + 1..self.items.len()).contains(at));
        let ends: Vec<_> = [(words, true)].into_iter().chain(ends).collect();
        let mut items = self.items.split_off(start).into_iter();
        let mut pieces = Vec::new();
        let (mut from, mut section) = (start, false);
        for (to, next) in ends.into_iter().chain([(usize::MAX, false)]) {
            let piece = kit::v_flex()
                .w_full()
                .children(items.by_ref().take(to - from));
            let element = piece.into_any_element();
            pieces.push(kit::columns::Piece { section, element });
            (from, section) = (to, next);
        }
        let size = (READER_MEASURE, XL);
        let scroll = self.view.jump.clone().unwrap_or_default();
        let columns = kit::columns(pieces, size, &self.view.columns, &scroll);
        self.items.push(columns);
    }

    fn heading(&mut self, title: impl Into<SharedString>) {
        self.section_heading(title.into(), self.items.is_empty());
    }

    fn section_heading(&mut self, title: SharedString, first: bool) {
        let document = self.text.document.as_ref().map(NoteFile::id);
        if let Some(landing) = &self.view.landing
            && landing.wants(document, &title)
        {
            let jump = kit::markdown::jump_here(landing.clone(), document, title.clone());
            self.items.push(jump.into_any_element());
        }
        let heading = self.ruled(title, first);
        self.push(heading);
    }

    /// The words of a stat block stand in columns, beside numbers that keep their size.
    fn prose_size(&self, tile: kit::ProseSize) -> kit::ProseSize {
        match self.text.stat_head {
            true => kit::ProseSize::Usual,
            false => tile,
        }
    }

    fn ruled(&self, title: SharedString, first: bool) -> gpui::Div {
        match self.view.layout {
            Layout::Tile(size) => kit::TileProse::heading(&title, first, self.prose_size(size)),
            _ => kit::ruled_heading(title, first),
        }
    }

    fn prose(&mut self, text: &SharedString) {
        let id = self.next_id("prose");
        let markdown = self.document_of(kit::Markdown::new(id, text.clone()));
        self.items.push(markdown);
    }

    fn sections(&mut self, text: &SharedString) {
        let at_top = self.items.is_empty();
        let id = self.next_id("sections");
        let note = self.text.entry.as_ref().is_some_and(|e| e.kind == "world");
        let markdown = kit::Markdown::new(id, text.clone());
        let markdown = match note {
            true => markdown.read_note().spelling(Default::default()),
            false => markdown.sections(at_top),
        };
        let markdown = self.document_of(markdown);
        self.items.push(markdown);
    }

    fn entry_markdown(&self, markdown: kit::Markdown) -> kit::Markdown {
        let roller = self.ctx.as_ref().and_then(crate::rolls::roller);
        let rules = self.text.entry.as_ref().is_some_and(|e| e.kind != "world");
        let rules = rules.then_some(match self.text.source.folder {
            Some(Folder::Campaign) | None => kit::markdown::Rules::Own,
            Some(_) => kit::markdown::Rules::Printed,
        });
        markdown
            .rules(rules)
            .document(self.text.document.clone())
            .entry(self.text.name.clone())
            .roll_source(self.text.rolls.clone(), roller)
    }

    fn document_of(&self, markdown: kit::Markdown) -> AnyElement {
        let view = &self.view;
        let markdown = self
            .linked(markdown)
            .when_some(view.jump.as_ref(), kit::Markdown::jump_in)
            .when_some(view.landing.as_ref(), kit::Markdown::lands);
        match view.layout {
            Layout::Tile(size) => kit::TileProse::show(markdown, self.prose_size(size)),
            Layout::Library => markdown.wide_tables().into_any_element(),
            Layout::Reader | Layout::Editor => markdown.into_any_element(),
        }
    }

    fn linked(&self, markdown: kit::Markdown) -> kit::Markdown {
        let view = &self.view;
        self.entry_markdown(markdown)
            .when_some(view.find.as_ref(), kit::Markdown::find)
            .when_some(view.destinations.clone(), |markdown, resolve| {
                markdown.destinations(move |target, from, cx| resolve(target, from, cx))
            })
            .when_some(view.on_note.clone(), |markdown, on_note| {
                markdown.on_note(move |to, window, cx| on_note(to, window, cx))
            })
            .when_some(view.on_own_note.clone(), |markdown, on_own| {
                markdown.on_own_note(move |note, window, cx| on_own(note, window, cx))
            })
            .when_some(view.on_named.clone(), |markdown, on_named| {
                markdown.on_named(move |words, window, cx| on_named(words, window, cx))
            })
    }

    /// The rules of a spell that is open in this entry. Its dice are the buttons above them: those
    /// of this cast.
    fn spell_rules(&self, markdown: kit::Markdown, spell: &SpellTile) -> kit::Markdown {
        let file = self.links.entry(spell.open).map(NoteFile::of);
        let index = self.ctx.as_ref();
        let index = index.and_then(|ctx| ctx.get(crate::requests::LINK_INDEX));
        let printed = file.as_ref().zip(index).is_some_and(|(file, index)| {
            let at = index.at_file(file.id(), file.path());
            at.is_some_and(|at| !index.items[at].is_private())
        });
        self.linked(markdown)
            .rules(printed.then_some(kit::markdown::Rules::Names))
            .document(file)
            .entry(spell.name.clone())
    }

    /// Opens an entry by the host's own way, else as a link in the text.
    fn opener(&self, place: usize) -> impl Fn(&mut Window, &mut App) + use<> {
        let link = self.links.entry(place).map(|entry| EntryLink {
            id: entry.id,
            path: entry.path.clone(),
            owner: self.links.owner(place),
        });
        let (open, follow) = (self.view.on_open.clone(), self.view.on_note.clone());
        move |window, cx| match (&link, &open, &follow) {
            (Some(link), Some(open), _) => open(link, window, cx),
            (Some(EntryLink { id, path, .. }), None, Some(follow)) => {
                let (id, path, heading) = (*id, path.clone(), None);
                follow(&Destination::Object { id, path, heading }, window, cx);
            }
            _ => {}
        }
    }

    fn link(&self, name: String, words: String, target: usize) -> kit::Link {
        let keys = self.keyboard(&format!("link-{name}"));
        let ring = keys.ring.then(|| format!("{FOCUSED}{words}").into());
        let entry = self.links.entry(target);
        let to = entry
            .filter(|_| self.links.has_card(target))
            .and_then(|entry| {
                let index = self.ctx.as_ref()?.get(crate::requests::LINK_INDEX)?;
                Some(index.entry_link(entry.id, &entry.path))
            });
        let open = self.opener(target);
        kit::Link::object(self.child(name), words, to)
            .keyboard(keys.focus, keys.reveal, ring)
            .keeps_ctrl(self.view.layout.tile())
            .on_click(move |_, window, cx| open(window, cx))
    }

    fn flags(&mut self) {
        let flags = self.text.entry.as_ref().map_or(&[][..], |e| &e.flags);
        if !flags.is_empty() {
            self.push(kit::gap(L));
        }
        for (at, flag) in flags.iter().enumerate() {
            let mut warning = kit::Message::new(kit::Tone::Warning, flag.message.clone());
            if let Some(fix) = self.view.on_fix_line.clone() {
                let line = flag.line;
                let button =
                    kit::Button::secondary(self.child(format!("fix-{at}")), "Fix in editor")
                        .name(format!("Fix line {line} in editor"));
                warning =
                    warning.action(button.on_click(move |_, window, cx| fix(&line, window, cx)));
            }
            self.push(parts::item(warning));
        }
    }

    /// The DM changed the copy of a sheet, so the reader shows each word of the file. Its numbers
    /// are not the present ones.
    fn old_numbers(&mut self, hp: &str) {
        let words = format!("The numbers below are from the last save of this note. Now: {hp}.");
        self.push(parts::item(kit::Message::new(kit::Tone::Warning, words)));
    }

    fn content(&mut self, resolved: Arc<Resolved>, columns: bool) {
        let text = self.text;
        let sheet = text.entry.as_ref().map(|entry| &entry.fields);
        if sheet.is_some_and(|fields| fields.contains_key("splat_external"))
            && let Some(member) = self.view.member.take()
        {
            self.push(kit::gap(S));
            self.push(member.numbers);
            let Some(own) = &text.own else {
                self.push(kit::gap(S));
                self.old_numbers(&member.hp);
                return details::draw(self, &text.parts, resolved);
            };
            return details::draw(self, own, resolved);
        }
        if let Some(summary) = &text.summary {
            self.prose(summary);
        }
        let start = self.items.len();
        if let Some(entry) = text.entry.as_ref().filter(|_| text.stat_head) {
            stat_block::stat_head(self, entry);
            let after = self.items.len();
            self.push(kit::gap(S));
            self.breaks.clear();
            details::draw(self, &text.parts, resolved);
            if columns {
                self.stat_columns(start, after);
            }
        } else {
            details::draw(self, &text.parts, resolved);
        }
        if let Some(entry) = text.entry.as_ref().filter(|e| class::lists_features(e)) {
            details::class_features(self, entry);
        }
        let Some(reading) = &text.reading else {
            return;
        };
        if reading.related.is_empty() {
            self.push(kit::gap(M));
            return;
        }
        self.heading(reading.related_heading.clone());
        for (at, (target, label)) in reading.related.iter().enumerate() {
            let reference = uuid::Uuid::parse_str(target)
                .map_or_else(|_| Reference::Key(target.clone()), Reference::Id);
            let line = match self.links.find(&reference) {
                Some((index, _)) => {
                    parts::item(self.link(format!("reading-{at}"), label.clone(), index))
                }
                None => parts::help(format!("{label} (unavailable)")),
            };
            self.push(line);
        }
    }

    fn quiet_section(&mut self, title: impl Into<SharedString>, rows: Vec<AnyElement>) {
        if !rows.is_empty() {
            let id = self.next_id("end-section");
            self.push_wide(kit::QuietSection::new(id, title).children(rows));
        }
    }

    fn end_sections(&mut self) {
        let Some(entry) = &self.text.entry else {
            return;
        };
        self.push(kit::gap(M));
        if let Some(words) = &self.text.source_text {
            let id = self.next_id("source-text");
            let markdown = self.document_of(kit::Markdown::new(id, words.clone()));
            self.quiet_section("Source text", vec![markdown]);
        }
        let rules = self.rules(entry);
        self.quiet_section("Automatic and manual rules", rules);
        let source = &self.text.source;
        let mut file: Vec<AnyElement> = [
            source.owner.clone(),
            source.path.clone(),
            format!("{} ID {}", human_label(&entry.kind), entry.id),
        ]
        .map(body_line)
        .into();
        file.extend(
            entry.key.clone().map(|key| {
                parts::item(kit::text(Type::Mono, colors().text, key)).into_any_element()
            }),
        );
        let sources = entry.fields.get("splat_sources");
        for source in sources.and_then(|v| v.as_sequence()).into_iter().flatten() {
            let part = |key| source.get(key).and_then(|v| v.as_str());
            file.push(body_line(match source.as_str() {
                Some(text) => text.to_owned(),
                None => format!(
                    "{} · {}",
                    part("title").unwrap_or("Source"),
                    part("locator").unwrap_or_default()
                ),
            }));
        }
        self.quiet_section("File and source", file);
    }

    fn rules(&mut self, entry: &Entry) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if !["world", "package"].contains(&entry.kind.as_str()) {
            let conversion = entry.fields.get("splat_conversion");
            let gaps = |key: &'static str| {
                let list = conversion.and_then(|c| c.get(key)?.as_sequence());
                list.into_iter().flatten().filter_map(|gap| gap.as_str())
            };
            let builtin = self.text.source.is_builtin();
            let open: Vec<&str> = gaps("engine_gaps")
                .filter(|gap| !builtin || !splat::content::adapters::is_implemented(gap))
                .collect();
            let support = match conversion.and_then(|c| c.get("status")?.as_str()) {
                Some("specified") if open.is_empty() => "Splat applies the listed rules.",
                Some("specified") => "Apply the rules below by hand.",
                Some("informational") => "Read this entry for reference. Apply its rules by hand.",
                Some("partial") => "Some rules are missing. Check the source text.",
                _ => "Splat cannot tell which rules it applies here.",
            };
            rows.push(body_line(support.to_owned()));
            let gaps = gaps("conversion_gaps").chain(open);
            rows.extend(gaps.map(|gap| body_line(human_label(gap))));
        }
        rows.extend(details::item_details(self, entry));
        for (title, words) in &self.text.technical {
            let id = self.next_id("technical");
            let markdown = self.linked(kit::Markdown::new(id, words.clone()).fields());
            let id = self.next_id("technical-section");
            let section = kit::QuietSection::new(id, title.clone()).child(markdown);
            rows.push(section.into_any_element());
        }
        rows
    }
}

fn body_line(words: String) -> AnyElement {
    parts::item(kit::body_text(words)).into_any_element()
}

pub(super) fn prose_text(text: &str) -> SharedString {
    presentation::printed_prose(text).into()
}

/// The name of an entry in Lookup, with what it is beside it.
pub(crate) fn name_line(name: &str, kind: Option<String>) -> gpui::Div {
    let name = kit::text(Type::Display, colors().text, name.to_owned()).min_w_0();
    let line = kit::wrapping_row().items_baseline().gap_x(S);
    line.child(name).children(kind.map(kit::secondary_text))
}

/// `member` is the line of a party member. Another sheet says when Splat read it.
pub(crate) fn lookup_subtitle(item: &Item, member: Option<String>) -> AnyElement {
    let external = item.entry.fields.get("splat_external");
    let read = external.and_then(|sheet| sheet.get("fetched_at")?.as_u64());
    let read = read.map(|read| crate::hermetic::now().saturating_sub(read));
    let read = read.map(|age| format!("Character · Sheet read {}", fetch_age(age)));
    let spell = item.entry.fields.get("splat_spell");
    let mut subtitle = crate::library::rule_kind(
        &item.subtitle,
        spell.and_then(crate::library::spell_kind),
        item.is_builtin(),
    );
    if !item.is_builtin() && !item.owner.is_empty() {
        subtitle.push_str(&format!(" · {}", item.owner));
    }
    let subtitle = member.or(read).unwrap_or(subtitle);
    let words = subtitle_words(&subtitle, Some(&item.entry));
    let words = (!subtitle.is_empty()).then(|| parts::help(words));
    div().children(words).into_any_element()
}

/// The picture of an entry, and the size that it has beside the title.
fn art(entry: &Entry, cx: &App) -> Option<(std::path::PathBuf, Pixels)> {
    Some((crate::art::entry_art(&host(cx)?, entry)?, XXL * 2.0))
}

/// The width of the title in one line, with its picture beside it.
pub(crate) fn title_width(title: &str, entry: &Entry, window: &Window, cx: &App) -> Pixels {
    let picture = art(entry, cx).map(|(_, size)| M + size + S);
    kit::measure::width(window, Type::Display, title) + picture.unwrap_or_default()
}

/// The picture of an entry, for the end of its first lines.
pub(crate) fn art_beside(entry: &Entry, cx: &App) -> Option<AnyElement> {
    let (path, size) = art(entry, cx)?;
    let art = img(path).size(size).object_fit(ObjectFit::Contain);
    let art = div().size(size).mr(S).flex_none().child(art);
    Some(kit::target(art, entry.name.clone()).into_any_element())
}

fn subtitle_words(subtitle: &str, entry: Option<&Entry>) -> String {
    let mut words: Vec<&str> = subtitle.split(" · ").collect();
    if let Some(entry) = entry {
        if !entry.flags.is_empty() && subtitle.starts_with(crate::design::icons::WARN) {
            words.remove(0);
        }
        let item = entry.fields.get("splat_item");
        let rarity = item
            .and_then(|item| item.get("rarity")?.as_str())
            .map(presentation::book_case);
        if words.get(1).copied() == presentation::spell_subtitle_fact(entry).as_deref()
            && words.len() > 1
        {
            words.remove(1);
        }
        words.retain(|part| Some(*part) != rarity.as_deref());
    }
    words.join(" · ")
}

pub fn title_with_art(title: &str, subtitle: &str, entry: Option<&Entry>, cx: &App) -> AnyElement {
    let words = kit::v_flex()
        .flex_1()
        .min_w(XXL)
        .child(parts::item(kit::text(
            Type::Display,
            colors().text,
            title.to_owned(),
        )))
        .children((!subtitle.is_empty()).then(|| parts::help(subtitle_words(subtitle, entry))));
    kit::flex_row()
        .items_start()
        .gap(M)
        .child(words)
        .children(entry.and_then(|entry| art_beside(entry, cx)))
        .into_any_element()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn assert_quiet_frame(shell: &mut crate::gui::harness::Shell, host: &str) {
    if let Err(loud) = quiet_frame(shell, host) {
        panic!("{loud}");
    }
}

#[cfg(test)]
pub(crate) fn quiet_frame(
    shell: &mut crate::gui::harness::Shell,
    host: &str,
) -> Result<(), String> {
    let first = frame_work(shell);
    if first.is_none() {
        return Ok(());
    }
    let Some(second) = frame_work(shell) else {
        return Ok(());
    };
    Err(format!(
        "{host}: a frame where nothing changed did work over an entry's words, in two frames: \
         {first:?} and {second:?} ([parse, reading, text, resolve, compare])"
    ))
}

#[cfg(test)]
fn frame_work(shell: &mut crate::gui::harness::Shell) -> Option<Vec<usize>> {
    let before = crate::library::view::entry_work_done();
    shell.update(|_, _, cx| cx.notify());
    let after = crate::library::view::entry_work_done();
    let work: Vec<_> = before
        .iter()
        .zip(after)
        .map(|(before, after)| after - before)
        .collect();
    work.iter().any(|n| *n > 0).then_some(work)
}
