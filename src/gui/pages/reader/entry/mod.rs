//! The one entry reader: the Library, Lookup, the run's side panel and
//! campaign entries call [`EntryView`], so an entry looks the same everywhere.
//!
//! ```ignore
//! use crate::gui::pages::reader::entry::{self, EntryView};
//! EntryView::new(("library-entry", entry.id), &entry.name, Some(&entry), &entry.body, origin, links)
//!     .on_open(cx.listener(|root, id: &Uuid, window, cx| …))   // a related, feature or spell link
//!     .jump_in(&state.scroll)
//! ```
//!
//! It draws, in the reader's measure: line warnings, a reading's summary, a creature's stat block
//! (identity, vitals, the ability table whose numbers roll, detail rows, rules prose with its
//! actions as tiles and its spells), or the common layout (an item's summary, a spell's facts,
//! the source's facts and prose, each section under its heading), a class's traits and features,
//! a reading's related entries, and then the closed end sections: Source text, Automatic and manual rules,
//! File and source.
//!
//! A pressed dice number asks for its roll in the app's state context (`rolls::take_ask`, taken
//! by the run or the preview stream); a pressed note link goes to Lookup through the frame logic,
//! as the Markdown view's do. A followed related, feature or spell link calls `on_open` with its
//! entry's id, read from `links` as the view is built; the host finds the entry by it at the press.
#![allow(
    dead_code,
    reason = "the Library, Lookup and Run pages call the entry view when their ports merge; tests call it now"
)]
use crate::state_context::StateContext;
pub(crate) mod combat;
mod details;
pub mod parts;
mod stat_block;
mod text;
pub mod tiles;
pub use text::EntryText;

use crate::design::memo::{Memo, Revision};
use crate::gui::kit;
use crate::gui::theme::{L, M, READER_MEASURE, Type, XL, XXL, colors};
use crate::library::spells::Resolved;
use crate::library::view::{Links, RunValues};
use crate::library::{class, presentation};
use crate::lookup::{ContentIndex, Folder};
use gpui::{
    AnyElement, App, ElementId, IntoElement, ObjectFit, ParentElement, RenderOnce, ScrollHandle,
    SharedString, Styled, StyledImage, Window, div, img, prelude::*,
};
use splat::content::{Entry, Reference};
use std::rc::Rc;
use std::sync::Arc;

/// A followed link's entry, by its id (`EntryView::on_open`).
pub type OnOpen = Rc<dyn Fn(&EntryLink, &mut Window, &mut App)>;
type OnFixLine = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// The entry a followed link names, as the view was built: its id and its file. A host opens
/// the entry with that id only while it is still that file (a reload moves places, and two files
/// can claim one id), and opens nothing when it is gone.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryLink {
    pub id: uuid::Uuid,
    pub path: String,
    /// The file's owner, when the links know it (`Links::owner`).
    pub owner: Option<String>,
}

impl EntryLink {
    /// The entry's place in `index` now, when it is still the same file.
    pub fn place_in(&self, index: &crate::lookup::ContentIndex) -> Option<usize> {
        let at = index.position(self.id)?;
        (index.items[at].entry.path == self.path).then_some(at)
    }
}

/// A pressed note link in the entry's words, with where it goes, as the reader of those words
/// found it (`kit::markdown::OnNote`).
pub use crate::gui::kit::markdown::OnNote;

/// A pressed bold name in the entry's words, with its words.
pub type OnNamed = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Where a note link or a bold name in the entry's words goes, as its host finds it
/// (`EntryView::destinations`).
pub type Written = Rc<
    dyn Fn(
        &crate::markdown_view::LinkTarget,
        Option<&crate::lookup::NoteFile>,
        &App,
    ) -> Option<crate::lookup::card::Destination>,
>;

/// Where an entry comes from, owned.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub path: String,
    pub owner: String,
    /// The file's folder. A Run snapshot belongs to its participant instead.
    pub folder: Option<Folder>,
}

impl Source {
    fn is_builtin(&self) -> bool {
        self.folder == Some(Folder::Builtin)
    }

    /// Where an index's item comes from.
    pub fn of_item(index: &ContentIndex, at: usize) -> Self {
        let item = &index.items[at];
        Self {
            path: item.entry.path.clone(),
            owner: item.owner.clone(),
            folder: Some(index.folder_of(at)),
        }
    }
}

/// The links of a content index, for an [`EntryView`].
pub fn index_links(index: Arc<crate::lookup::ContentIndex>) -> Rc<dyn Links> {
    Rc::new(IndexLinks(index))
}

/// A content index as the reader's links.
struct IndexLinks(Arc<crate::lookup::ContentIndex>);

impl Links for IndexLinks {
    fn find(&self, reference: &Reference) -> Option<(usize, String)> {
        self.0.find(reference)
    }
    fn find_spell(&self, reference: &Reference) -> Result<(usize, String), &'static str> {
        self.0.find_spell(reference)
    }
    fn spells_named_in(&self, text: &str) -> Vec<(usize, String)> {
        self.0.spells_named_in(text)
    }
    fn spell_named(&self, name: &str) -> Option<(usize, String)> {
        self.0.spell_named(name)
    }
    fn entry(&self, index: usize) -> Option<&Entry> {
        self.0.entry(index)
    }
    fn is_builtin(&self, index: usize) -> bool {
        self.0.is_builtin(index)
    }
    fn spell_cache(&self) -> Option<&crate::library::spells::SpellCache> {
        self.0.spell_cache()
    }
    fn revision(&self) -> Revision {
        self.0.revision()
    }
}

/// An entry as the reader shows it.
#[derive(IntoElement)]
pub struct EntryView {
    id: ElementId,
    /// The revisions of what the entry's words come from (one source gives its revision twice),
    /// and what makes them into the reader's text when they are new ([`EntryText`]).
    words: (Revision, Revision),
    make: Box<dyn FnOnce() -> EntryText>,
    links: Rc<dyn Links>,
    empty_value_block: bool,
    values: Option<RunValues>,
    combat: Option<combat::Card>,
    related: Option<AnyElement>,
    on_open: Option<OnOpen>,
    on_fix_line: Option<OnFixLine>,
    on_note: Option<OnNote>,
    on_own_note: Option<OnNamed>,
    on_named: Option<OnNamed>,
    destinations: Option<Written>,
    jump: Option<ScrollHandle>,
    landing: Option<kit::markdown::Landing>,
    /// The pane's find: the entry's prose marks its matches (`find`).
    find: Option<kit::FindHandle>,
    layout: Layout,
    /// The caller's element in place of the drawn sections (`text`).
    text: Option<AnyElement>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Reader,
    Editor,
    Tile,
    Library,
}

/// Keep the scroll bar at the last reading column. Editors, wide tables
/// and comparisons can use the entire pane.
#[derive(Clone, Copy)]
pub(crate) enum LibraryWidth {
    Pair,
    Triple,
    Full,
}

impl LibraryWidth {
    pub(crate) fn pair() -> gpui::Pixels {
        READER_MEASURE * 2. + XL + crate::gui::theme::SCROLL_BAR_WIDTH
    }

    fn triple() -> gpui::Pixels {
        Self::pair() + XL + READER_MEASURE
    }

    pub(crate) fn limit(self) -> Option<gpui::Pixels> {
        match self {
            Self::Pair => Some(Self::pair()),
            Self::Triple => Some(Self::triple()),
            Self::Full => None,
        }
    }
}

/// A pin owns its layout. The file kind determines which controls and links it has.
pub(crate) fn pinned(
    tile: &str,
    index: Arc<ContentIndex>,
    at: usize,
    (scroll, find): (&ScrollHandle, &kit::FindHandle),
    open: OnOpen,
    follow: OnNote,
    bold: OnNamed,
) -> AnyElement {
    let item = &index.items[at];
    if item.is_note() {
        let id = ElementId::Name(format!("screen-{tile}-text").into());
        return crate::gui::pages::world::reader::pinned_note(
            id, index, at, scroll, find, follow, bold,
        );
    }
    let id = ElementId::Name(format!("screen-{tile}-entry-{}", item.entry.id).into());
    let links = index_links(index.clone());
    let mut view = EntryView::of_item(id, index, at, links)
        .jump_in(scroll)
        .find(find);
    view.layout = Layout::Tile;
    view.on_open = Some(open);
    view.on_note = Some(follow);
    view.on_named = Some(bold);
    view.into_any_element()
}

impl Layout {
    fn heading(self, title: SharedString, first: bool) -> gpui::Div {
        match self {
            Self::Tile => kit::TileProse::heading(&title, first),
            Self::Reader | Self::Editor | Self::Library => parts::section_heading(title, first),
        }
    }

    fn prose(self, document: kit::Markdown) -> AnyElement {
        match self {
            Self::Tile => kit::TileProse::show(document),
            Self::Reader | Self::Editor => document.into_any_element(),
            Self::Library => document.wide_tables().into_any_element(),
        }
    }
}

impl EntryView {
    /// The entry whose words are of the versions `words` (the revisions of what they come
    /// from: an index's item, a draft's parse, a run's step; one source gives its revision
    /// twice); `make` reads them into the reader's text ([`EntryText::new`]) only when the view
    /// has no text for those versions yet, so it is made once per change, not per frame. And
    /// what its links can open (`index_links`, or `Rc::new(NoLinks)`).
    pub fn new(
        id: impl Into<ElementId>,
        words: (Revision, Revision),
        make: impl FnOnce() -> EntryText + 'static,
        links: Rc<dyn Links>,
    ) -> Self {
        Self {
            id: id.into(),
            words,
            make: Box::new(make),
            links,
            empty_value_block: false,
            values: None,
            combat: None,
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
            layout: Layout::Reader,
            text: None,
        }
    }

    /// The entry at place `at` of `index` (Lookup's, a DM screen tile's), its text kept by the
    /// item's revision.
    pub fn of_item(
        id: impl Into<ElementId>,
        index: Arc<crate::lookup::ContentIndex>,
        at: usize,
        links: Rc<dyn Links>,
    ) -> Self {
        let revision = index.items[at].revision();
        Self::new(
            id,
            (revision, revision),
            move || {
                let item = &index.items[at];
                EntryText::read(
                    &item.entry.name,
                    Some(&item.entry),
                    item.reading().cloned(),
                    &item.entry.body,
                    Source::of_item(&index, at),
                )
            },
            links,
        )
    }

    /// Tests: the entry `name`, its parsed `entry` and its `body`, from `source`, as the words
    /// of version `words` (made once outside the frame).
    #[cfg(test)]
    pub(crate) fn of_words(
        id: impl Into<ElementId>,
        words: Revision,
        (name, entry, body): (&str, Option<&Entry>, &str),
        source: Source,
        links: Rc<dyn Links>,
    ) -> Self {
        let (name, entry, body) = (name.to_owned(), entry.cloned(), body.to_owned());
        Self::new(
            id,
            (words, words),
            move || EntryText::new(&name, entry.as_ref(), &body, source),
            links,
        )
    }

    /// The Library can fit several reading columns beside its lists.
    pub fn library(mut self) -> Self {
        self.layout = Layout::Library;
        self
    }

    /// The caller drew a value block above the entry, and that block drew no row: the prose
    /// starts without the reader's own gap. Line warnings keep the gap after them.
    pub fn empty_value_block(mut self, empty: bool) -> Self {
        self.empty_value_block = empty;
        self
    }

    /// Values from an open run: the vitals show them, and the printed values
    /// under them where they differ. The saved entry stays unchanged.
    pub(crate) fn combat(mut self, card: combat::Card) -> Self {
        self.combat = Some(card);
        self
    }

    pub fn run(mut self, values: RunValues) -> Self {
        self.values = Some(values);
        self
    }

    /// The caller's element in place of the entry's drawn sections (a world entry the DM can
    /// edit: its text editor). The line warnings above it and the related entries and closed
    /// end sections after it stay the view's.
    pub fn text(mut self, text: impl IntoElement) -> Self {
        self.text = Some(text.into_any_element());
        self
    }

    /// Only the editor fills the pane. Warnings and references keep their reading width.
    pub fn editor(mut self, editor: impl IntoElement) -> Self {
        self.layout = Layout::Editor;
        self.text(editor)
    }

    /// The caller's related entries, after the entry's own content.
    pub fn related(mut self, related: impl IntoElement) -> Self {
        self.related = Some(related.into_any_element());
        self
    }

    /// Where the note links and bold names in the entry's words go, for a host that follows
    /// them by its own rule (the Library's): their cards show that value. The default is the
    /// link index's (`ContentIndex::note_link`, `bold_name`), where Lookup opens them. An entry
    /// link's is its links' (`Links::destination`).
    pub fn destinations(
        mut self,
        resolve: impl Fn(
            &crate::markdown_view::LinkTarget,
            Option<&crate::lookup::NoteFile>,
            &App,
        ) -> Option<crate::lookup::card::Destination>
        + 'static,
    ) -> Self {
        self.destinations = Some(Rc::new(resolve));
        self
    }

    crate::gui::kit::event_handler!(
        /// A followed related, feature or spell link, with the entry it names: its id, read from
        /// the links this view was drawn with. The host finds the entry by that id in its own
        /// entries at the press, as a reload between the draw and the press moves every place
        /// (and a gone entry opens nothing).
        on_open(&EntryLink)
    );

    crate::gui::kit::event_handler!(
        /// Open a flagged value at its source line when this host can edit the entry.
        on_fix_line(&usize)
    );

    crate::gui::kit::event_handler!(
        /// A pressed note link in the entry's words goes to `handler`, not to Lookup. Web links, bold names and dice keep
        /// the reader's routing.
        on_note(&crate::lookup::card::Destination)
    );

    crate::gui::kit::event_handler!(
        /// A pressed note link in the entry's own words goes to `handler` with the link's words, for
        /// a host that resolves them by its own rule from this entry (the Library's). The reader of
        /// an embed in the words never takes it (`kit::markdown::Markdown::on_own_note`).
        on_own_note(&str)
    );

    crate::gui::kit::event_handler!(
        /// A pressed bold name in the entry's words goes to `handler` with its words, not to
        /// Lookup. Web links, note links (see `on_note`) and dice keep the reader's routing.
        on_named(&str)
    );

    /// The scroll column the entry is in: a control that takes the keyboard by Tab comes into
    /// its view.
    pub fn jump_in(mut self, handle: &ScrollHandle) -> Self {
        self.jump = Some(handle.clone());
        self
    }

    /// The pane the entry is drawn in, by its side of the pane's typed jump to a heading
    /// (`kit::markdown::PaneJump`): only that pane's jump lands on the entry's headings.
    pub fn lands(mut self, landing: &kit::markdown::Landing) -> Self {
        self.landing = Some(landing.clone());
        self
    }

    /// The pane's find marks prose, stat rows, facts and action tiles, and brings the current match into view.
    pub fn find(mut self, find: &kit::FindHandle) -> Self {
        self.find = Some(find.clone());
        self
    }

    /// The entry drawn now with links the caller borrows (the Library's own notes, which it does
    /// not share), in place of the links given to `new`.
    /// Return the width the Library should reserve for this layout.
    pub(crate) fn render_with(
        self,
        links: &dyn Links,
        room: gpui::Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, LibraryWidth) {
        let (body, width) = self.build(links, room >= LibraryWidth::triple(), window, cx);
        (body.into_any_element(), width)
    }
}

/// The app's state context, where rolls and note links are left for the frame logic.
fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<kit::markdown::Host>()
        .map(|host| host.0.clone())
}

/// The column an entry's parts go into, in order, and what drawing them needs.
pub(super) struct Out<'w> {
    combat: Option<combat::Card>,
    pub id: ElementId,
    /// The entry's words, as the reader reads them (made once per version).
    pub text: &'w EntryText,
    pub window: &'w Window,
    /// The links this view is built with: a followed link's place in them gives its entry's id
    /// as the view is built (`Out::entry_id`).
    pub links: &'w dyn Links,
    pub ctx: Option<StateContext>,
    pub on_open: Option<OnOpen>,
    pub on_note: Option<OnNote>,
    pub on_own_note: Option<OnNamed>,
    pub on_named: Option<OnNamed>,
    /// Where the words' note links and bold names go (`EntryView::destinations`).
    pub destinations: Option<Written>,
    pub jump: Option<ScrollHandle>,
    /// The pane's side of its typed jump to a heading (`EntryView::lands`).
    pub landing: Option<kit::markdown::Landing>,
    /// The pane's find (`EntryView::find`).
    pub find: Option<kit::FindHandle>,
    /// Tables may pass the measure: every other part keeps it itself.
    layout: Layout,
    items: Vec<AnyElement>,
    count: usize,
    /// The app, for the focus handles of the view's controls (`Out::keyboard`).
    pub app: &'w App,
    /// The view's controls' focus handles, and which of them showed the ring last frame.
    keys: Rc<std::cell::RefCell<Keys>>,
}

/// An entry view's controls' focus handles (tiles, ability numbers), by name, kept between
/// frames; and which showed the focus ring in the last frame.
#[derive(Default)]
struct Keys {
    handles: std::collections::HashMap<String, gpui::FocusHandle>,
    shown: std::collections::HashMap<String, bool>,
}

/// A control's keyboard: its focus handle (a tab stop), whether it shows the ring (the keyboard
/// is on it), and, in the frame it takes the keyboard, the reveal that brings it into the
/// reader's view.
pub struct Keyboard {
    find: Option<kit::FindHandle>,
    pub focus: gpui::FocusHandle,
    pub ring: bool,
    pub reveal: Option<AnyElement>,
}

impl Keyboard {
    /// Put it on `element`: a Tab stop with the ring (`kit::focus`), carrying the reader's own
    /// reveal, and in tests named `Focus: <name>` while it shows the ring.
    pub fn on<E>(self, element: E, name: &str) -> E
    where
        E: InteractiveElement + ParentElement + gpui::Styled,
    {
        let ring = if self.ring {
            kit::focus::Ring::Border
        } else {
            kit::focus::Ring::None
        };
        let element =
            kit::focus::tab_stop_due(element, &self.focus, ring, false).children(self.reveal);
        if self.ring {
            kit::target(element, format!("{}{name}", kit::markdown::FOCUSED))
        } else {
            element
        }
    }

    /// A quiet kit button with this keyboard, the one way an entry part makes a button (the
    /// design lint's `reader-button`): the button keeps the focus handle, and the reveal and
    /// the test name lie over it, so Tab to it scrolls it into view.
    pub fn quiet(self, id: impl Into<gpui::ElementId>, name: &str) -> kit::Button {
        self.quiet_named(id, name, name)
    }

    /// A short label such as Cast may repeat. The keyboard and the accessible
    /// name both identify the particular spell or counter.
    pub fn quiet_named(
        self,
        id: impl Into<gpui::ElementId>,
        label: &str,
        name: &str,
    ) -> kit::Button {
        let button = kit::Button::quiet(id, label.to_owned())
            .when(label != name, |button| button.name(name.to_owned()));
        self.button(button, name)
    }

    pub fn secondary_named(
        self,
        id: impl Into<gpui::ElementId>,
        label: &str,
        name: &str,
    ) -> kit::Button {
        let button = kit::Button::secondary(id, label.to_owned()).name(name.to_owned());
        self.button(button, name)
    }

    fn button(self, button: kit::Button, name: &str) -> kit::Button {
        let over = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(self.reveal);
        let over = if self.ring {
            kit::target(over, format!("{}{name}", kit::markdown::FOCUSED))
        } else {
            over
        };
        button.track(&self.focus).mark(over)
    }
}

impl Out<'_> {
    /// The keyboard of the control `name` (see [`Keyboard`]).
    pub fn keyboard(&self, name: &str) -> Keyboard {
        let focus = self.control_focus(name);
        let mut keys = self.keys.borrow_mut();
        let ring = focus.is_focused(self.window) && self.window.last_input_was_keyboard();
        let was = keys.shown.insert(name.to_owned(), ring).unwrap_or(false);
        let reveal = (ring && !was)
            .then_some(self.jump.as_ref())
            .flatten()
            .map(|_| kit::reveal::reveal(kit::reveal::Align::Least).into_any_element());
        Keyboard {
            find: self.find.clone(),
            focus,
            ring,
            reveal,
        }
    }

    /// A disclosure can hand focus to its first control before the panel is drawn.
    fn control_focus(&self, name: &str) -> gpui::FocusHandle {
        self.keys
            .borrow_mut()
            .handles
            .entry(name.to_owned())
            .or_insert_with(|| self.app.focus_handle().tab_stop(true))
            .clone()
    }

    /// One scroll area and Tab order, including when a splitter forces a wrap.
    fn columns(&mut self, start: usize, splits: &[usize]) {
        let end = self.items.len();
        let mut parts = self.items.split_off(start).into_iter();
        let mut row = kit::flex_row().flex_wrap().items_start().gap_x(XL);
        let mut from = start;
        for to in splits.iter().copied().chain([end]) {
            row = row.child(
                kit::v_flex()
                    .w(READER_MEASURE)
                    .max_w_full()
                    .min_w_0()
                    .children(parts.by_ref().take(to - from)),
            );
            from = to;
        }
        self.items.push(row.into_any_element());
    }

    /// Mark a stat or fact row, without moving its text or changing the control's target.
    fn fact_mark(&mut self, words: impl FnOnce() -> String) -> Option<AnyElement> {
        let id = self.next_id("fact");
        kit::find::row_mark(self.find.as_ref(), &id, words)
    }

    /// A part at the reader's measure.
    pub fn push(&mut self, element: impl IntoElement) {
        let element = if self.layout != Layout::Reader {
            div()
                .w_full()
                .max_w(READER_MEASURE)
                .child(element)
                .into_any_element()
        } else {
            element.into_any_element()
        };
        self.items.push(element);
    }

    /// The rule and closed reference sections belong to the whole entry.
    fn push_reference(&mut self, element: impl IntoElement) {
        if self.layout == Layout::Library {
            self.items.push(element.into_any_element());
        } else {
            self.push(element);
        }
    }

    /// Markdown or an editor that keeps its own measure.
    pub fn push_prose(&mut self, element: AnyElement) {
        self.items.push(element);
    }

    /// Imported rules text with its run-in titles (made by [`prose_text`]), as a part.
    pub fn prose(&mut self, text: &SharedString) {
        let id = self.next_id("prose");
        let markdown = self.markdown(id, text);
        self.push_prose(markdown);
    }

    /// Plain sections that follow one another, each under its heading, as one document
    /// (`kit::markdown::push_section`): one placement and one Tab order for all of them.
    pub fn sections(&mut self, text: &SharedString) {
        let at_top = self.items.is_empty();
        let id = self.next_id("sections");
        let markdown = self.document_of(
            kit::Markdown::new(id, text.clone())
                .when(
                    self.text
                        .entry
                        .as_ref()
                        .is_some_and(|entry| entry.kind == "world"),
                    |reader| reader.read_note().spelling(Default::default()),
                )
                .sections(kit::markdown::SectionLook::Entry, at_top),
        );
        self.push_prose(markdown);
    }

    /// A new child id for the next part named `name`.
    pub fn next_id(&mut self, name: &str) -> ElementId {
        self.count += 1;
        parts::child(&self.id, format!("{name}-{}", self.count))
    }

    /// A section heading (`XL` above it unless it is first), where a typed jump lands.
    pub fn heading(&mut self, title: impl Into<SharedString>) {
        self.section_heading(title, self.items.is_empty());
    }

    fn section_heading(&mut self, title: impl Into<SharedString>, first: bool) {
        let title = title.into();
        if let Some(landing) = &self.landing
            && landing.wants(self.document_id(), &title)
        {
            self.items.push(
                kit::markdown::jump_here(landing.clone(), self.document_id(), title.clone())
                    .into_any_element(),
            );
        }
        self.push(self.layout.heading(title, first));
    }

    /// The id of the entry shown.
    fn document_id(&self) -> Option<uuid::Uuid> {
        self.text.document.as_ref().map(crate::lookup::NoteFile::id)
    }

    /// The Reader's Markdown of this entry, of words made once with the entry's text.
    pub fn markdown(&self, id: ElementId, text: &SharedString) -> AnyElement {
        self.document_of(kit::Markdown::new(id, text.clone()))
    }

    fn entry_markdown(&self, markdown: kit::Markdown) -> kit::Markdown {
        markdown
            .document(self.text.document.clone())
            .entry(self.text.name.clone())
            .roll_source(
                self.text.rolls.clone(),
                self.ctx.as_ref().and_then(crate::rolls::roller),
            )
    }

    /// A Markdown document of this entry, in its reader.
    fn document_of(&self, markdown: kit::Markdown) -> AnyElement {
        let mut markdown = self.entry_markdown(markdown);
        if let Some(handle) = &self.jump {
            markdown = markdown.jump_in(handle);
        }
        if let Some(landing) = &self.landing {
            markdown = markdown.lands(landing);
        }
        if let Some(find) = &self.find {
            markdown = markdown.find(find);
        }
        self.layout.prose(self.notes_to_caller(markdown))
    }

    /// The Reader's Markdown as compact field rows.
    pub fn compact_markdown(&self, id: ElementId, text: &SharedString) -> AnyElement {
        let markdown = self
            .entry_markdown(kit::Markdown::new(id, text.clone()).fields())
            .when_some(self.find.as_ref(), |markdown, find| markdown.find(find));
        self.notes_to_caller(markdown).into_any_element()
    }

    /// The caller's note links, when it takes them.
    fn notes_to_caller(&self, markdown: kit::Markdown) -> kit::Markdown {
        let markdown = match self.destinations.clone() {
            Some(written) => {
                markdown.destinations(move |target, from, cx| written(target, from, cx))
            }
            None => markdown,
        };
        let markdown = match self.on_note.clone() {
            Some(on_note) => markdown.on_note(move |to, window, cx| on_note(to, window, cx)),
            None => markdown,
        };
        let markdown = match self.on_own_note.clone() {
            Some(on_own) => markdown.on_own_note(move |note, window, cx| on_own(note, window, cx)),
            None => markdown,
        };
        match self.on_named.clone() {
            Some(on_named) => {
                markdown.on_named(move |words, window, cx| on_named(words, window, cx))
            }
            None => markdown,
        }
    }

    /// The id of the entry at `place` in the links.
    pub fn entry_id(&self, place: usize) -> Option<EntryLink> {
        self.links.entry(place).map(|entry| EntryLink {
            id: entry.id,
            path: entry.path.clone(),
            owner: self.links.owner(place),
        })
    }

    /// A link that opens the entry at `target` in the links (by its id, at the press). Its card
    /// shows where its host finds it goes (`destinations`).
    pub fn link(&self, name: String, words: String, target: usize) -> kit::Link {
        let on_open = self.on_open.clone();
        let id = self.entry_id(target);
        // Its keyboard is the view's: on Tab it comes into the reader's view.
        let keys = self.keyboard(&format!("link-{name}"));
        let ring = keys
            .ring
            .then(|| SharedString::from(format!("{}{words}", kit::markdown::FOCUSED)));
        let to = id
            .as_ref()
            .filter(|_| self.links.has_card(target))
            .and_then(|entry| {
                let index = self.ctx.as_ref()?.get(crate::requests::LINK_INDEX)?;
                Some(index.entry_link(entry.id, &entry.path))
            });
        let link = kit::Link::object(parts::child(&self.id, name), words, to);
        link.keyboard(keys.focus, keys.reveal, ring)
            .on_click(move |_, window, cx| {
                if let (Some(on_open), Some(id)) = (&on_open, &id) {
                    on_open(id, window, cx);
                }
            })
    }
}

/// A stat block's spells: each spell its lists name is a tile under the list's label, and a line
/// after the lists has the spells the entry gives or its words name that no list showed.
pub(super) struct SpellLinks<'a> {
    entry: &'a Entry,
    resolved: Arc<Resolved>,
    links: &'a dyn Links,
    next_list: usize,
    next_cast: usize,
    shown: Vec<usize>,
}

impl RenderOnce for EntryView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let links = self.links.clone();
        self.build(&*links, false, window, cx).0
    }
}

/// Rules text with its run-in titles, as `Out::prose` draws it: made once with the entry's text.
pub(super) fn prose_text(text: &str) -> SharedString {
    crate::library::presentation::printed_prose(text).into()
}

impl EntryView {
    fn build(
        self,
        links: &dyn Links,
        three: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::Div, LibraryWidth) {
        // The entry's words as the reader reads them, made once per version of them.
        let make = self.make;
        let layout = if three { "text-three" } else { "text" };
        let (text, width) = window
            .use_keyed_state(parts::child(&self.id, layout), cx, |_, _| {
                Memo::<(Revision, Revision), (Arc<EntryText>, LibraryWidth)>::new()
            })
            .update(cx, |kept, _| {
                kept.get_or(self.words, || {
                    let mut text = make();
                    let mut width = LibraryWidth::Pair;
                    if self.layout == Layout::Library
                        && let text::Content::Common {
                            stat_head: false,
                            parts,
                        } = &mut text.content
                    {
                        width = details::library_columns(parts, three);
                    }
                    (Arc::new(text), width)
                })
                .clone()
            });
        // A styled stat block's Spellcasting through the links, resolved once per version of
        // the entry's words and of the links, kept with the text: a quiet frame resolves and
        // compares nothing.
        let spells = match (&text.content, text.entry.as_ref()) {
            (text::Content::Styled(_), Some(entry)) => {
                let key = (self.words.0, self.words.1, links.revision());
                let kept = window.use_keyed_state(parts::child(&self.id, "spells"), cx, |_, _| {
                    Memo::<(Revision, Revision, Revision), Arc<Resolved>>::new()
                });
                Some(kept.update(cx, |kept, _| {
                    kept.get_or(key, || crate::library::spells::resolve(entry, links))
                        .clone()
                }))
            }
            _ => None,
        };
        let ctx = host(cx);
        let entry = text.entry.as_ref();
        let keys = window
            .use_keyed_state(parts::child(&self.id, "keyboard"), cx, |_, _| {
                Rc::new(std::cell::RefCell::new(Keys::default()))
            })
            .read(cx)
            .clone();
        let mut out = Out {
            combat: self.combat,
            id: self.id.clone(),
            text: &text,
            window,
            app: cx,
            keys,
            links,
            ctx,
            on_open: self.on_open.clone(),
            on_note: self.on_note.clone(),
            on_own_note: self.on_own_note.clone(),
            on_named: self.on_named.clone(),
            destinations: self.destinations.clone(),
            jump: self.jump.clone(),
            landing: self.landing.clone(),
            find: self.find.clone(),
            layout: self.layout,
            items: Vec::new(),
            count: 0,
        };
        // The gap before the prose separates it from what is above. Line warnings need it; an
        // empty value block does not.
        let lead_gap = (!self.empty_value_block && self.layout != Layout::Tile)
            || entry.is_some_and(|entry| !entry.flags.is_empty());
        if let Some(entry) = entry
            && !entry.flags.is_empty()
        {
            // One `L` after the kind line, also before a warning.
            out.push(kit::gap(L));
            for (at, flag) in entry.flags.iter().enumerate() {
                let mut warning = kit::Message::new(kit::Tone::Warning, flag.message.clone());
                if let Some(fix) = self.on_fix_line.clone() {
                    let line = flag.line;
                    warning = warning.action(
                        kit::Button::secondary(
                            parts::child(&self.id, format!("fix-{at}")),
                            "Fix in editor",
                        )
                        .name(format!("Fix line {line} in editor"))
                        .on_click(move |_, window, cx| fix(&line, window, cx)),
                    );
                }
                out.push(parts::item(warning));
            }
        }
        match self.text {
            Some(caller) => {
                // The caller's text takes the place of the sections, after the same gap.
                if lead_gap {
                    out.push(kit::gap(L));
                }
                out.push_prose(caller);
            }
            None => content(
                &mut out,
                &text,
                spells,
                links,
                self.values.as_ref(),
                lead_gap,
            ),
        }
        if let Some(related) = self.related {
            out.push(related);
        }
        if entry.is_some() {
            out.push(kit::gap(L));
            out.push_reference(parts::rule());
            reference(&mut out, &text);
        }
        // Rules text keeps its measure in a wide side panel too.
        let body = kit::v_flex()
            .w_full()
            .when(self.layout == Layout::Reader, |column| {
                column.max_w(READER_MEASURE)
            })
            .relative()
            .child(kit::markdown::select::body(
                self.id,
                out.text.document.clone(),
            ))
            .children(out.items)
            .child(kit::markdown::select::end());
        (body, width)
    }
}

/// What the entry says. `lead_gap` is false when nothing above needs a gap before the first
/// prose.
fn content(
    out: &mut Out<'_>,
    text: &EntryText,
    spells: Option<Arc<Resolved>>,
    links: &dyn Links,
    values: Option<&RunValues>,
    lead_gap: bool,
) {
    let entry = text.entry.as_ref();
    let reading = text.reading.as_ref();
    if let Some(summary) = &text.summary {
        if lead_gap {
            out.push(kit::gap(L));
        }
        let id = out.next_id("summary");
        let summary = out.markdown(id, summary);
        out.push_prose(summary);
    }
    let start = out.items.len();
    let has_stats = match &text.content {
        text::Content::Styled(_) => true,
        text::Content::Common { stat_head, .. } => *stat_head,
    };
    if has_stats && let Some(entry) = entry {
        stat_block::stat_head(out, entry, values);
    }
    let after_stats = out.items.len();
    match (&text.content, entry, spells) {
        (text::Content::Styled(sections), Some(entry), Some(resolved)) => {
            let mut spells = SpellLinks {
                entry,
                resolved,
                links,
                next_list: 0,
                next_cast: 0,
                shown: Vec::new(),
            };
            stat_block::show(out, sections, values, &mut spells);
        }
        (text::Content::Common { parts, .. }, _, _) => {
            // A creature the DM wrote has no source text to style. Its numbers still lead; the
            // reader adds no lead gap after the stat head.
            details::draw(out, parts, text.summary.is_some(), lead_gap && !has_stats);
        }
        // `build` resolves the spells of every styled entry.
        (text::Content::Styled(_), _, _) => {}
    }
    if out.layout == Layout::Library && start < after_stats && after_stats < out.items.len() {
        out.columns(start, &[after_stats]);
    }
    if let Some(entry) = entry.filter(|entry| class::lists_features(entry)) {
        details::class_features(out, entry, links);
    }
    if let Some(reading) = reading {
        reading_view(out, reading, links);
    }
}

/// A reading's related entries, each a link (or `unavailable`).
fn reading_view(out: &mut Out<'_>, reading: &splat::content::Reading, links: &dyn Links) {
    if reading.related.is_empty() {
        out.push(kit::gap(M));
        return;
    }
    out.heading(reading.related_heading.clone());
    for (at, (target, label)) in reading.related.iter().enumerate() {
        let reference = uuid::Uuid::parse_str(target)
            .map_or_else(|_| Reference::Key(target.clone()), Reference::Id);
        if let Some((index, _)) = links.find(&reference) {
            let link = out.link(format!("reading-{at}"), label.clone(), index);
            out.push(parts::item(link));
        } else {
            out.push(parts::item(kit::secondary_text(format!(
                "{label} (unavailable)"
            ))));
        }
    }
}

/// What is rarely wanted, closed: the source's words, what Splat applies from the entry (whether
/// it does, its gaps, an item's fields and the data it reads), and where the entry comes from.
/// "Automatic and manual rules" is the one name for that data, here and in the docs.
fn reference(out: &mut Out<'_>, text: &EntryText) {
    let entry = text.entry.as_ref();
    let source = &text.source;
    let styled = text.reference.styled;
    out.push(kit::gap(M));
    if let Some(words) = &text.reference.source_text {
        let id = out.next_id("source-text");
        let markdown = out.markdown(id, words);
        let section = kit::QuietSection::new(out.next_id("source-text-section"), "Source text")
            .child(markdown);
        out.push_reference(section);
    }
    let c = colors();
    let line = |words: String| parts::item(kit::body_text(words));
    let mono = |words: String| parts::item(kit::text(Type::Mono, c.text, words));
    let mut applies: Vec<AnyElement> = Vec::new();
    if let Some(entry) = entry.filter(|entry| !["world", "package"].contains(&entry.kind.as_str()))
    {
        let conversion = entry.fields.get("splat_conversion");
        let status = conversion
            .and_then(|c| c.get("status"))
            .and_then(|s| s.as_str());
        let gap_list = |key: &'static str| {
            conversion
                .and_then(move |c| c.get(key))
                .and_then(|v| v.as_sequence())
                .into_iter()
                .flatten()
                .filter_map(|gap| gap.as_str())
        };
        let open_gaps: Vec<&str> = gap_list("engine_gaps")
            // Only built-in rules can be on the implemented list. A note cannot claim it by name.
            .filter(|gap| !source.is_builtin() || !splat::content::adapters::is_implemented(gap))
            .collect();
        let support = match status {
            Some("specified") if open_gaps.is_empty() => "Splat applies the listed rules.",
            Some("specified") => "Apply the rules below by hand.",
            Some("informational") => "Read this entry for reference. Apply its rules by hand.",
            Some("partial") => "Some rules are missing. Check the source text.",
            _ => "Splat cannot tell which rules it applies here.",
        };
        applies.push(line(support.to_owned()).into_any_element());
        for gap in gap_list("conversion_gaps").chain(open_gaps.iter().copied()) {
            applies.push(line(crate::design::reader::human_label(gap)).into_any_element());
        }
    }
    let item_details = entry.map_or_else(Vec::new, |entry| details::item_details(out, entry));
    let has_item_details = !item_details.is_empty();
    applies.extend(item_details);
    // A styled entry shows its data in its own layout; an item's data stays with its fields.
    if !styled || has_item_details {
        for (title, words) in &text.reference.technical {
            let id = out.next_id("technical");
            let markdown = out.compact_markdown(id, words);
            applies.push(
                kit::QuietSection::new(out.next_id("technical-section"), title.clone())
                    .child(markdown)
                    .into_any_element(),
            );
        }
    }
    if !applies.is_empty() {
        let section = kit::QuietSection::new(out.next_id("applies"), "Automatic and manual rules")
            .children(applies);
        out.push_reference(section);
    }
    // An unreadable file has no source or support details to report.
    let Some(entry) = entry else {
        return;
    };
    let mut body: Vec<AnyElement> = Vec::new();
    body.push(line(source.owner.clone()).into_any_element());
    body.push(line(source.path.clone()).into_any_element());
    body.push(
        line(format!(
            "{} ID {}",
            crate::design::reader::human_label(&entry.kind),
            entry.id
        ))
        .into_any_element(),
    );
    if let Some(key) = &entry.key {
        body.push(mono(key.clone()).into_any_element());
    }
    if let Some(sources) = entry
        .fields
        .get("splat_sources")
        .and_then(|v| v.as_sequence())
    {
        for source in sources {
            if let Some(text) = source.as_str() {
                body.push(line(text.to_owned()).into_any_element());
                continue;
            }
            let title = source
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Source");
            let locator = source.get("locator").and_then(|v| v.as_str()).unwrap_or("");
            body.push(line(format!("{title} · {locator}")).into_any_element());
        }
    }
    let section =
        kit::QuietSection::new(out.next_id("identifiers"), "File and source").children(body);
    out.push_reference(section);
}

/// Lookup has no file line, so the kind line also identifies the source.
pub(crate) fn lookup_head(item: &crate::lookup::Item, title: &str, cx: &App) -> AnyElement {
    let mut subtitle = crate::library::rule_kind(
        &item.subtitle,
        item.entry
            .fields
            .get("splat_spell")
            .and_then(crate::library::spell_kind),
        item.is_builtin(),
    );
    if !item.is_builtin() && !item.owner.is_empty() {
        subtitle.push_str(" · ");
        subtitle.push_str(&item.owner);
    }
    div()
        .max_w(READER_MEASURE)
        .child(title_with_art(title, &subtitle, Some(&item.entry), cx))
        .into_any_element()
}

/// Leave the warning mark to the notice, rarity to the item's identity line and
/// a spell's level and school to its casting facts. Keep the source with the title.
pub fn title_with_art(title: &str, subtitle: &str, entry: Option<&Entry>, cx: &App) -> AnyElement {
    let subtitle = if let Some(entry) = entry {
        let rarity = entry
            .fields
            .get("splat_item")
            .and_then(|item| item.get("rarity"))
            .and_then(|value| value.as_str());
        let spell_fact = presentation::spell_subtitle_fact(entry);
        let mut parts_of = subtitle.split(" · ");
        if !entry.flags.is_empty() && subtitle.starts_with(crate::design::icons::WARN) {
            parts_of.next();
        }
        parts_of
            .enumerate()
            .filter(|(at, part)| *at != 1 || Some(*part) != spell_fact.as_deref())
            .map(|(_, part)| part)
            .filter(|part| rarity.is_none_or(|rarity| *part != presentation::book_case(rarity)))
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        subtitle.to_owned()
    };
    let art = entry.and_then(|entry| host(cx).and_then(|ctx| crate::art::entry_art(&ctx, entry)));
    kit::flex_row()
        .items_start()
        .gap(M)
        .child(
            kit::v_flex()
                .flex_1()
                .min_w(XXL)
                .child(parts::title(title.to_owned()))
                .child(parts::subtitle(subtitle)),
        )
        .children(art.map(|path| {
            kit::target(
                div()
                    .size(XXL * 2.0)
                    .flex_none()
                    .child(img(path).size(XXL * 2.0).object_fit(ObjectFit::Contain)),
                title.to_owned(),
            )
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests;

/// Tests: a frame where nothing changed does no work over an entry's words (issue 1017): it
/// makes no text, reads no `splat_reading`, resolves no Spellcasting and compares no entry's
/// or document's words with a kept copy (`library::view::EntryWork`, and the Markdown view's
/// `WORDS_COMPARED`). `host` names the reader on screen, for the message.
#[cfg(test)]
pub(crate) fn assert_quiet_frame(shell: &mut crate::gui::harness::Shell, host: &str) {
    if let Err(loud) = quiet_frame(shell, host) {
        panic!("{loud}");
    }
}

/// As `assert_quiet_frame`, with the fault as the result, so a test of several hosts collects
/// each host's before it asserts. A background result (a Library load that ends, and so sets
/// the draft again) can land in the first measured frame: that frame's work is a change, not a
/// quiet frame's. So when the first frame did work, a second one must do none; work done on
/// every frame shows in both.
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
         {first:?} and {second:?} ([parse, reading, text, resolve, compare], documents compared)"
    ))
}

/// Tests: the work over an entry's words that one frame did, when it did any.
#[cfg(test)]
fn frame_work(shell: &mut crate::gui::harness::Shell) -> Option<(Vec<usize>, usize)> {
    let counts = || {
        (
            crate::library::view::entry_work_done(),
            kit::markdown::WORDS_COMPARED.get(),
        )
    };
    let before = counts();
    shell.update(|_, _, cx| cx.notify());
    let after = counts();
    let work: Vec<_> = before
        .0
        .iter()
        .zip(after.0)
        .map(|(before, after)| after - before)
        .collect();
    let compared = after.1 - before.1;
    (work.iter().any(|n| *n > 0) || compared > 0).then_some((work, compared))
}
