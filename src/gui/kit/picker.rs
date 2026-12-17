//! A searchable picker (`docs/design-system.md`, Widgets): a choice of one object from a list that
//! grows with the campaign (every encounter, every event, every World note). A trigger like a
//! drop-down's opens a raised layer with a search field over a key list. Use it in place of a
//! `Dropdown` for any list that can grow with the campaign.
//!
//! **Cost.** The caller never hands over its rows. It gives a [`PickerSource`], which the picker
//! asks for what it needs: the matches of the words once for each change of the words or of the
//! source's revision ([`PickerSource::find`]), and the rows in view as they are drawn
//! ([`PickerSource::rows`], with a range). A redraw, a key and an open cost O(rows on screen).
//!
//! **Identity.** A row is known by its object's key, never by its place or its words: two objects
//! with one name are two rows (the source gives each a `detail` that tells them apart), the act
//! is told the key, and the active row follows its object when the rows change under it. When the
//! active object leaves the source (a sync removed it), no row is active, so no key acts on the
//! row in its place.
//!
//! **Keys.** The search has the keyboard as the layer opens; typing filters, and makes the first
//! match active. Up, Down, Page Up and Page Down move the active row from the search and from the
//! list, Home and End from the list; Enter chooses it, from both. Escape closes the layer and
//! gives the keyboard back to the trigger (the root's Escape, `menu::escape_open_popup`). A press
//! outside closes it and does nothing else (`menu::dismiss_outside`). Tab leaves the search for
//! the list, and the list as a key list does.
//!
//! **Optional rows.** Show Clear first unless the picker offers Create. In that case
//! put matches first, followed by Clear and Create. All are rows of the same key list.
use super::field::SearchEdit;
use super::menu::{ChoiceFrame, close_open_popup, is_open, open_from};
use super::{KeyList, ListEffect};
use super::{Row, TextField, target};
use crate::gui::icons;
use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::{Density, ICON_SLOT, MIN_TARGET, S, Type, XS, colors};
use crate::matching::choices::{ChoiceDetail, ChoiceList, ChoiceRow, Found as ChoiceMatches};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
    div, px,
};
use std::ops::Range;
use std::rc::Rc;

/// Open picker `id` from code, as a press on its trigger does: a menu item that names it (an
/// encounter's group's `Move to another encounter…`). Its search takes the keyboard as it
/// draws; Escape gives the keyboard back to what had it.
pub fn open(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) {
    super::menu::open_popup(id, window, cx);
}

/// The rows in view at most; more scroll.
pub const PAGE: usize = 8;

/// The layer's least width.
const MIN_WIDTH: Pixels = px(240.0);

/// What a picker lists, asked by the picker for only what it draws. `V` is the view that owns
/// the data (the root); each call reads it as it is now.
pub trait PickerSource<V>: 'static {
    /// A row's identity: its object's id.
    type Key: Clone + PartialEq + std::fmt::Debug + 'static;
    /// The rows that hold some words, as [`find`](Self::find) made them: places in an index, or
    /// keys. Read only through `count`, `rows` and `position`.
    type Matches: 'static;
    /// What changes whenever the rows can change (a read of the notes, a draft's name). O(1).
    type Revision: Clone + PartialEq + 'static;

    fn revision(&self, view: &V) -> Self::Revision;

    /// A kind icon for pickers whose rows act immediately instead of choosing a value.
    fn row_icon(&self) -> Option<&'static str> {
        None
    }

    /// The rows that hold `words` (trimmed and in lower case; empty: every row), in the list's
    /// order. Called once for each change of the words or of the revision, never per frame. It
    /// reads an index where the caller has one; a caller with none may make one pass over its
    /// objects here, and says so.
    fn find(&self, view: &V, words: &str) -> Self::Matches;

    fn count(&self, matches: &Self::Matches) -> usize;

    /// Initial match for a nonempty search. The index just past the last match
    /// selects Create if available. None waits for an explicit choice.
    /// By default, accept the first match, or Create when there are none.
    fn preselect(&self, _: &V, _: &Self::Matches, _: &str, _: bool) -> Option<usize> {
        Some(0)
    }

    /// Ranked note searches recompute the implicit choice when files change.
    /// Ordinary pickers keep their first choice by identity, as before.
    fn ranked(&self, _: &Self::Matches) -> bool {
        false
    }

    /// A restricted list can hide Create for a name taken outside its matches.
    fn allow_create(&self, _: &V, _: &Self::Matches, _: &str) -> bool {
        true
    }

    /// The destination of a new object. Show it before the user chooses Create.
    fn create_detail(&self, _: &V, _: &str) -> Option<Detail> {
        None
    }

    /// Rows `range` of `matches` (the rows in view, or the one a key made active).
    fn rows(
        &self,
        view: &V,
        matches: &Self::Matches,
        range: Range<usize>,
    ) -> Vec<PickerRow<Self::Key>>;

    /// Where the object `key` is in `matches`, if it is there: asked only when the revision
    /// changed under an active row, to keep that row's object active.
    fn position(&self, view: &V, matches: &Self::Matches, key: &Self::Key) -> Option<usize>;
}

/// One row as the source gives it.
pub struct PickerRow<K> {
    pub key: K,
    pub words: SharedString,
    /// What tells this row from another of the same words, in quiet `Small` after the words.
    pub detail: Option<Detail>,
}

impl<K> PickerRow<K> {
    /// A duplicate name shows its file, or its numbered place when the list supplies one.
    /// A creature's source uses the same field as a file but reads from the start.
    pub fn choice(
        row: ChoiceRow<K>,
        place_label: Option<&str>,
        file: fn(SharedString) -> Detail,
    ) -> Self {
        Self {
            key: row.key,
            words: row.words.into(),
            detail: row.detail.and_then(|detail| match detail {
                ChoiceDetail::File(path) => Some(file(path.into())),
                ChoiceDetail::Place(at) => {
                    place_label.map(|label| Detail::Words(format!("{label} {at}").into()))
                }
            }),
        }
    }
}

/// Read the revision and index together. Return `None` for a missing or stale index.
type ReadChoices<V, K, R> = fn(&V) -> Option<(R, &ChoiceList<K>)>;
type Preview = dyn Fn(&str) -> Detail;

/// A picker source for an existing name index. Only the rows in view need their words.
pub struct Indexed<V, K, R> {
    read: ReadChoices<V, K, R>,
    exclude: Option<K>,
    place_label: Option<&'static str>,
    icon: Option<&'static str>,
    row_at: Option<fn(&V, usize) -> PickerRow<K>>,
    preview: Option<Box<Preview>>,
}

impl<V, K, R> Indexed<V, K, R> {
    /// Show the indexed words and distinguish duplicates by file.
    pub fn new(read: ReadChoices<V, K, R>) -> Self {
        Self {
            read,
            exclude: None,
            place_label: None,
            icon: None,
            row_at: None,
            preview: None,
        }
    }

    pub fn excluding(mut self, key: K) -> Self {
        self.exclude = Some(key);
        self
    }

    /// Distinguish duplicates without files by their place, e.g. “Event 3”.
    pub fn place_label(mut self, label: &'static str) -> Self {
        self.place_label = Some(label);
        self
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Draw live data for a place in the index without copying its search words.
    pub fn row_at(mut self, row: fn(&V, usize) -> PickerRow<K>) -> Self {
        self.row_at = Some(row);
        self
    }

    /// Show what the same action will do for both an indexed and an entered name.
    pub fn preview(mut self, preview: impl Fn(&str) -> Detail + 'static) -> Self {
        self.preview = Some(Box::new(preview));
        self
    }
}

impl<V: 'static, K, R> PickerSource<V> for Indexed<V, K, R>
where
    K: Clone + Eq + std::hash::Hash + std::fmt::Debug + 'static,
    R: Clone + PartialEq + 'static,
{
    type Key = K;
    type Matches = Option<ChoiceMatches>;
    type Revision = Option<R>;

    fn revision(&self, view: &V) -> Option<R> {
        (self.read)(view).map(|(revision, _)| revision)
    }

    fn row_icon(&self) -> Option<&'static str> {
        self.icon
    }

    fn find(&self, view: &V, words: &str) -> Self::Matches {
        let (_, list) = (self.read)(view)?;
        Some(list.find(words, self.exclude.as_slice()))
    }

    fn count(&self, found: &Self::Matches) -> usize {
        found.as_ref().map_or(0, ChoiceMatches::len)
    }

    fn create_detail(&self, _: &V, words: &str) -> Option<Detail> {
        self.preview.as_ref().map(|preview| preview(words))
    }

    fn rows(&self, view: &V, found: &Self::Matches, range: Range<usize>) -> Vec<PickerRow<K>> {
        let (Some((_, list)), Some(found)) = ((self.read)(view), found) else {
            return Vec::new();
        };
        let mut rows = if let Some(row) = self.row_at {
            range
                .filter_map(|at| found.place(at))
                .map(|at| row(view, at))
                .collect::<Vec<_>>()
        } else {
            list.rows(found, range)
                .into_iter()
                .map(|row| PickerRow::choice(row, self.place_label, Detail::Path))
                .collect()
        };
        if let Some(preview) = &self.preview {
            for row in &mut rows {
                row.detail.get_or_insert_with(|| preview(&row.words));
            }
        }
        rows
    }

    fn position(&self, view: &V, found: &Self::Matches, key: &K) -> Option<usize> {
        let (_, list) = (self.read)(view)?;
        list.position(found.as_ref()?, key)
    }
}

/// What tells a row from another of its words.
#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    /// Words, cut at their end when they do not fit.
    Words(SharedString),
    /// A file's path, cut at its start: its end tells two files apart. When the file is
    /// named as the row is, the row shows only its folder, since the file name is the same
    /// for two rows of one name and would fill the room.
    Path(SharedString),
}

impl Detail {
    /// The words drawn after the row's `words`.
    fn shown(&self, words: &str) -> SharedString {
        match self {
            Self::Words(detail) => detail.clone(),
            Self::Path(path) => match crate::design::layout::picker_folder(path, words) {
                Some(folder) => SharedString::from(folder.to_owned()),
                None => path.clone(),
            },
        }
    }
}

/// What the DM chose.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick<K> {
    /// The object of this key.
    Row(K),
    /// The `clear` row: no choice.
    Clear,
    /// The `create` row, with the typed words (trimmed).
    Create(String),
}

/// What the act of a pick answers. `Refused`: it did nothing, and why. The picker stays open
/// with its words, its rows and its active row, and shows the reason over its list, so the DM
/// can pick again or leave by Escape.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Took,
    /// A hosted list stays intact until its owner completes the deferred action.
    Deferred,
    Refused(SharedString),
}

/// The act of a pick, on the view that owns the data.
type OnPick<V, K> = Rc<dyn Fn(&mut V, Pick<K>, &str, &mut Window, &mut Context<V>) -> Answer>;
type Alternate<V> = Rc<dyn Fn(&mut V, &str, &mut Window, &mut Context<V>)>;

/// A searchable picker. Make it in the view's render with [`Picker::new`] and draw it as a child.
#[derive(IntoElement)]
pub struct Picker<V: 'static, S: PickerSource<V>> {
    id: ElementId,
    name: SharedString,
    source: Rc<S>,
    view: Entity<V>,
    chosen: Option<(SharedString, Option<S::Key>)>,
    placeholder: SharedString,
    search_name: SharedString,
    initial_search: SharedString,
    clear: Option<SharedString>,
    create: Option<SharedString>,
    alternate: Option<(SharedString, Alternate<V>)>,
    density: Density,
    trigger_type: Type,
    shortcut: Option<SharedString>,
    one_line: bool,
    width: Option<Pixels>,
    choices_width: Option<Pixels>,
    blocked: Option<SharedString>,
    on_pick: Option<OnPick<V, S::Key>>,
}

impl<V: 'static, S: PickerSource<V>> Picker<V, S> {
    /// A picker named `name` (its accessible name) over `source`, in the view of `cx`.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        source: S,
        cx: &mut Context<V>,
    ) -> Self {
        let name = name.into();
        Self {
            id: id.into(),
            search_name: format!("Find in {name}").into(),
            initial_search: SharedString::default(),
            name,
            source: Rc::new(source),
            view: cx.entity(),
            chosen: None,
            placeholder: SharedString::default(),
            clear: None,
            create: None,
            alternate: None,
            density: Density::Read,
            trigger_type: Type::Body,
            shortcut: None,
            one_line: false,
            width: None,
            choices_width: None,
            blocked: None,
            on_pick: None,
        }
    }

    /// What the trigger shows: the chosen object's words, and its key (its row shows a check).
    /// `None` as the key: no object is chosen (the `clear` row shows the check).
    pub fn chosen(mut self, words: impl Into<SharedString>, key: Option<S::Key>) -> Self {
        self.chosen = Some((words.into(), key));
        self
    }

    /// Words shown while nothing is chosen.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// The search field's name and faint hint (`Find an encounter`).
    pub fn search_name(mut self, name: impl Into<SharedString>) -> Self {
        self.search_name = name.into();
        self
    }

    /// A row for no choice, with these words (`Any encounter`).
    pub fn clear(mut self, words: impl Into<SharedString>) -> Self {
        self.clear = Some(words.into());
        self
    }

    /// A row that makes a new object of the typed words, with this verb (`Create`): it reads
    /// `Create “words”` while words are typed.
    pub fn create(mut self, verb: impl Into<SharedString>) -> Self {
        self.create = Some(verb.into());
        self
    }

    /// Add an explicit alternative directly after Create. It never becomes the default.
    pub fn create_alternate(
        mut self,
        label: impl Into<SharedString>,
        action: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.alternate = Some((label.into(), Rc::new(action)));
        self
    }

    pub fn density(mut self, density: Density) -> Self {
        self.density = density;
        self
    }

    /// Include the keyboard shortcut with the full name on hover.
    pub fn shortcut(mut self, chord: impl Into<SharedString>) -> Self {
        self.shortcut = Some(chord.into());
        self
    }

    pub fn one_line(mut self) -> Self {
        self.one_line = true;
        self
    }

    /// The chosen object is the page title. Keep its caret beside its name.
    pub fn title(mut self) -> Self {
        self.trigger_type = Type::Title;
        self
    }

    /// A fixed width (default: its parent's).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// Give a lookup with long details a second line and a wider list if
    /// its column permits. The trigger uses its usual width.
    pub fn choices_width(mut self, width: Pixels) -> Self {
        self.choices_width = Some(width);
        self
    }

    /// Nothing can be picked now: it still opens, by a press or a key, and its layer holds only
    /// `reason` (`menu::blocked_reason`).
    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.blocked = reason.map(Into::into);
        self
    }

    /// Start each open with a search kept by the caller, for example
    /// on return from creating an object. Does not replace typing.
    pub fn initial_search(mut self, words: impl Into<SharedString>) -> Self {
        self.initial_search = words.into();
        self
    }

    /// What a pick does. The layer has closed when it runs; a refusal opens it again as it was
    /// (`Answer::Refused`).
    pub fn on_pick(
        self,
        handler: impl Fn(&mut V, Pick<S::Key>, &mut Window, &mut Context<V>) -> Answer + 'static,
    ) -> Self {
        self.on_search_pick(move |view, pick, _, window, cx| handler(view, pick, window, cx))
    }

    /// Keep the search words for destinations that reveal the matched passage.
    pub fn on_search_pick(
        mut self,
        handler: impl Fn(&mut V, Pick<S::Key>, &str, &mut Window, &mut Context<V>) -> Answer + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

/// A row in the list. Layout maps these choices to their visible positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Clear,
    Create,
    Alternate,
    Match(usize),
}

/// The rows of the list as they stand: whether each optional row shows, and the matches' count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Layout {
    clear: bool,
    create: bool,
    alternate: bool,
    matches: usize,
}

impl Layout {
    // Empty search keeps Clear in sight. When the user types a new name, the
    // matches come first and the commands follow them.
    fn lead(self) -> usize {
        usize::from(self.clear && !self.create)
    }

    fn count(self) -> usize {
        usize::from(self.clear)
            + usize::from(self.create)
            + usize::from(self.alternate)
            + self.matches
    }

    fn slot(self, row: usize) -> Option<Slot> {
        if self.row(Slot::Clear) == Some(row) {
            return Some(Slot::Clear);
        }
        if self.row(Slot::Create) == Some(row) {
            return Some(Slot::Create);
        }
        if self.row(Slot::Alternate) == Some(row) {
            return Some(Slot::Alternate);
        }
        let at = row.checked_sub(self.lead())?;
        (at < self.matches).then_some(Slot::Match(at))
    }

    fn row(self, slot: Slot) -> Option<usize> {
        match slot {
            Slot::Clear => self
                .clear
                .then_some(if self.create { self.matches } else { 0 }),
            Slot::Create => self
                .create
                .then_some(self.matches + usize::from(self.clear)),
            Slot::Alternate => self
                .alternate
                .then_some(self.matches + usize::from(self.clear) + 1),
            Slot::Match(at) => (at < self.matches).then_some(self.lead() + at),
        }
    }
}

/// The active row's identity, kept apart from its place so it follows its object.
#[derive(Clone, Debug, PartialEq)]
enum Active<K> {
    Clear,
    Create,
    Alternate,
    Row(K),
}

/// The words' matches, for the revision and the words they were found for.
struct Found<M, R> {
    revision: R,
    words: String,
    /// The opening label stays a prefilled label until the DM edits it.
    prefilled: bool,
    matches: M,
}

/// A picker's own state, kept under its id: the one owner of its words, its matches, its
/// active row and its scroll.
struct PickerState<K, M, R> {
    words: String,
    found: Option<Found<M, R>>,
    /// The results' version: it moves each time `found` is made again. A drawn row's press
    /// carries the version it was drawn from.
    version: u64,
    layout: Layout,
    list: KeyList,
    active: Option<Active<K>>,
    /// The layer was open in the last frame: the search takes the keyboard once, as it opens.
    was_open: bool,
    /// Why the last pick was refused (`Answer::Refused`), until the words change or the next
    /// pick.
    refused: Option<SharedString>,
}

impl<K, M, R> Default for PickerState<K, M, R> {
    fn default() -> Self {
        Self {
            words: String::new(),
            found: None,
            version: 0,
            layout: Layout::default(),
            list: KeyList::default(),
            active: None,
            was_open: false,
            refused: None,
        }
    }
}

/// The options a refresh needs from the picker: whether it has its optional rows.
#[derive(Clone, Copy)]
struct Rows {
    clear: bool,
    create: bool,
    alternate: bool,
}

/// A row as it was drawn: its choice and the results' version. A press acts on it only while
/// the results are the same, and then on its choice, never on a place.
#[derive(Clone)]
struct Drawn<K> {
    choice: Active<K>,
    version: u64,
}

impl<K: Clone + PartialEq, M, R: Clone + PartialEq> PickerState<K, M, R> {
    /// The one path that makes the matches agree with the source and the words, for a draw, a
    /// key and a press alike. A ranked search recomputes its suggestion when
    /// the files change. An explicit choice follows its object or clears if it
    /// disappears. True when the rows changed.
    fn refresh<V, S>(&mut self, source: &S, view: &V, rows: Rows, start: Option<&Active<K>>) -> bool
    where
        S: PickerSource<V, Key = K, Matches = M, Revision = R>,
    {
        let revision = source.revision(view);
        let words = self.words.trim().to_lowercase();
        let (same_revision, same_words) = self.found.as_ref().map_or((false, false), |found| {
            (found.revision == revision, found.words == words)
        });
        if same_revision && same_words {
            return false;
        }
        let matches = source.find(view, &words);
        let create =
            rows.create && !words.is_empty() && source.allow_create(view, &matches, &words);
        let layout = Layout {
            clear: rows.clear,
            create,
            alternate: create && rows.alternate,
            matches: source.count(&matches),
        };
        let opened = self.found.is_none();
        self.layout = layout;
        // As it opens, the chosen row is active (and in view); when the rows change under the
        // words, the active object keeps the keyboard where it now is; gone, no row is active.
        let keep = if opened { start } else { self.active.as_ref() };
        let prefilled = opened || same_words && self.found.as_ref().is_some_and(|f| f.prefilled);
        let suggest = self.list.suggested() || (!same_words && (!opened || start.is_none()));
        // Some sources require an explicit choice for ambiguous or weak matches.
        let first = || {
            if words.is_empty() {
                return None;
            }
            let at = source.preselect(view, &matches, &words, prefilled)?;
            if at == layout.matches {
                layout.row(Slot::Create)
            } else {
                layout.row(Slot::Match(at))
            }
        };
        let row = if suggest {
            first()
        } else {
            match keep {
                None => None,
                Some(Active::Clear) => layout.row(Slot::Clear),
                Some(Active::Create) => layout.row(Slot::Create),
                Some(Active::Alternate) => layout.row(Slot::Alternate),
                Some(Active::Row(key)) => source
                    .position(view, &matches, key)
                    .and_then(|at| layout.row(Slot::Match(at))),
            }
        };
        self.list.replace_results(row, None, !same_words);
        if suggest && !words.is_empty() && source.ranked(&matches) {
            self.list.mark_suggested();
        }
        self.found = Some(Found {
            revision,
            words,
            prefilled,
            matches,
        });
        self.version += 1;
        if suggest || !same_words || row.is_none() {
            self.active = row.and_then(|row| self.identity(row, source, view));
        }
        true
    }

    /// The identity of row `row`: one row asked of the source for a match.
    fn identity<V, S>(&self, row: usize, source: &S, view: &V) -> Option<Active<K>>
    where
        S: PickerSource<V, Key = K, Matches = M, Revision = R>,
    {
        match self.layout.slot(row)? {
            Slot::Clear => Some(Active::Clear),
            Slot::Create => Some(Active::Create),
            Slot::Alternate => Some(Active::Alternate),
            Slot::Match(at) => {
                let found = self.found.as_ref()?;
                let row = source.rows(view, &found.matches, at..at + 1).pop()?;
                Some(Active::Row(row.key))
            }
        }
    }

    /// A key in the search (`from_field`) or in the list: what it did, and whether the rows
    /// changed since the last draw (a sync, words typed before a frame). They agree again
    /// first, and the key moves from the active object's new place, or from none. A key that
    /// is not the list's is `Pass` whatever changed: it goes on to the field.
    fn key<V, S>(
        &mut self,
        source: &S,
        view: &V,
        (rows, start): (Rows, Option<&Active<K>>),
        keystroke: &gpui::Keystroke,
        from_field: bool,
    ) -> (Outcome<K>, bool)
    where
        S: PickerSource<V, Key = K, Matches = M, Revision = R>,
    {
        let changed = self.refresh(source, view, rows, start);
        let count = self.layout.count();
        let outcome = match self.list.key(keystroke, count, PAGE, from_field) {
            None => Outcome::Pass,
            Some(ListEffect::Select(row)) => {
                self.active = self.identity(row, source, view);
                Outcome::Moved
            }
            Some(ListEffect::Open(_)) => self
                .active
                .as_ref()
                .cloned()
                .map_or(Outcome::Moved, Outcome::Pick),
        };
        (outcome, changed)
    }

    /// What a press on `drawn` picks: its choice, while the results are the ones it was drawn
    /// from (`changed`: a refresh just made them again). A row of earlier results picks
    /// nothing.
    fn press(&self, drawn: &Drawn<K>, changed: bool) -> Option<Active<K>> {
        (!changed && drawn.version == self.version).then(|| drawn.choice.clone())
    }

    /// The layer closed: the next open starts with no words and no active row.
    fn close(&mut self) {
        self.refused = None;
        self.words.clear();
        self.found = None;
        self.layout = Layout::default();
        self.list.reset();
        self.active = None;
    }
}

/// What a key or a press did.
#[derive(Debug, PartialEq)]
enum Outcome<K> {
    /// Not the picker's key.
    Pass,
    /// The active row moved, or the rows changed under it.
    Moved,
    Pick(Active<K>),
}

impl<V: 'static, S: PickerSource<V>> RenderOnce for Picker<V, S> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = is_open(&self.id, window, cx);
        // Blocked: its layer holds only the reason (`menu::blocked_reason`).
        let held = self.blocked.clone().filter(|_| open);
        let open = open && held.is_none();
        let chosen_set = self.chosen.is_some();
        let (words, key) = self
            .chosen
            .map_or((None, None), |(words, key)| (Some(words), key));
        let column = ChoiceFrame {
            id: self.id.clone(),
            name: self.name.clone(),
            trigger_label: None,
            words,
            placeholder: self.placeholder.clone(),
            blocked: self.blocked.clone(),
            width: self.width,
            density: self.density,
            locked_look: false,
            focus: false,
            one_line: self.one_line,
            shortcut: self.shortcut,
            ty: self.trigger_type,
        }
        .column(window, cx);
        let column = match held {
            Some(reason) => {
                let reason = super::menu::blocked_reason(reason);
                open_from(column, &self.id, true, reason, window, cx)
            }
            None => column,
        };
        let state = window.use_keyed_state(child(&self.id, "picker"), cx, |_, _| {
            PickerState::<S::Key, S::Matches, S::Revision>::default()
        });
        if !open {
            // Closed: nothing is asked of the source, and the next open starts afresh.
            state.update(cx, |state, _| {
                if state.was_open {
                    state.was_open = false;
                    state.close();
                }
            });
            return column;
        }
        let stacked = self.choices_width.is_some();
        let width = self.choices_width.map_or(MIN_WIDTH, |width| {
            super::layer::trigger_of(&self.id, window, cx).map_or(width, |(_, room)| {
                width.min((room.size.width - S * 2.).max(px(0.)))
            })
        });
        let part = Part {
            id: self.id.clone(),
            source: self.source,
            view: self.view,
            state,
            rows: Rows {
                clear: self.clear.is_some(),
                create: self.create.is_some(),
                alternate: self.alternate.is_some(),
            },
            start: match &key {
                Some(key) => Some(Active::Row(key.clone())),
                None if self.clear.is_some() && chosen_set => Some(Active::Clear),
                None => None,
            },
            on_pick: self.on_pick,
            alternate: self.alternate,
            stacked,
            row_height: if stacked {
                Density::Glance.row()
            } else {
                self.density.control()
            },
            popup: true,
        };
        let first = part.state.update(cx, |state, cx| {
            let view = part.view.read(cx);
            if !state.was_open {
                self.initial_search.as_ref().clone_into(&mut state.words);
            }
            part.refresh_in(state, view);
            !std::mem::replace(&mut state.was_open, true)
        });
        let (words, layout) = {
            let state = part.state.read(cx);
            (state.words.clone(), state.layout)
        };
        let field_state = part.state.clone();
        let field_view = part.view.clone();
        let field = TextField::new(child(&self.id, "search"), words.clone())
            .search()
            .placeholder(format!("{}…", self.search_name))
            .name(self.search_name.clone())
            .focus(first)
            .on_change(move |words: &str, _, cx| {
                field_state.update(cx, |state, _| {
                    state.refused = None;
                    words.clone_into(&mut state.words);
                });
                field_view.update(cx, |_, cx| cx.notify());
            });
        let keys = part.clone();
        let field = field.list_keys(move |event, window, cx| keys.key(event, true, window, cx));
        let mut content = v_flex().min_w(width).child(div().py(XS).child(field));
        if let Some(why) = part.state.read(cx).refused.clone() {
            content = content.child(super::menu::blocked_reason(why));
        }
        if layout.matches == 0 && !words.trim().is_empty() {
            content = content.child(
                div()
                    .px(S)
                    .py(XS)
                    .child(super::secondary_text(crate::design::no_matches("choices"))),
            );
        }
        if layout.count() > 0 {
            let rows = part.clone();
            let keys = part.clone();
            let (clear, create, chosen) = (self.clear, self.create, key);
            let list = part.state.read(cx).list.draw(
                child(&self.id, "list"),
                format!("{} choices", self.name),
                part.row_height,
                (layout.count(), PAGE),
                move |range, _, cx| {
                    rows.rows(range, (&clear, &create, chosen_set.then_some(&chosen)), cx)
                },
                move |event, window, cx| keys.key(event, false, window, cx),
            );
            content = content.child(list);
        }
        open_from(column, &self.id, true, content, window, cx)
    }
}

/// An open picker's parts, shared by its field's keys, its list's keys and its rows.
struct Part<V: 'static, S: PickerSource<V>> {
    id: ElementId,
    source: Rc<S>,
    view: Entity<V>,
    state: Entity<PickerState<S::Key, S::Matches, S::Revision>>,
    rows: Rows,
    /// The row active as it opens: the chosen object, else `clear` when nothing is chosen.
    start: Option<Active<S::Key>>,
    on_pick: Option<OnPick<V, S::Key>>,
    alternate: Option<(SharedString, Alternate<V>)>,
    row_height: Pixels,
    stacked: bool,
    /// The list is in the picker's own layer, which a pick closes (`Hosted`: the host's).
    popup: bool,
}

impl<V: 'static, S: PickerSource<V>> Clone for Part<V, S> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            source: Rc::clone(&self.source),
            view: self.view.clone(),
            state: self.state.clone(),
            rows: self.rows,
            start: self.start.clone(),
            on_pick: self.on_pick.clone(),
            alternate: self.alternate.clone(),
            row_height: self.row_height,
            stacked: self.stacked,
            popup: self.popup,
        }
    }
}

impl<V: 'static, S: PickerSource<V>> Part<V, S> {
    fn refresh_in(
        &self,
        state: &mut PickerState<S::Key, S::Matches, S::Revision>,
        view: &V,
    ) -> bool {
        state.refresh(&*self.source, view, self.rows, self.start.as_ref())
    }

    /// A key in the search (`from_field`) or in the list.
    fn key(&self, event: &KeyDownEvent, from_field: bool, window: &mut Window, cx: &mut App) {
        if self.keystroke(&event.keystroke, from_field, window, cx) {
            cx.stop_propagation();
        }
    }

    /// A key in the search (`from_field`) or in the list: true when the picker took it.
    fn keystroke(
        &self,
        keystroke: &gpui::Keystroke,
        from_field: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let (outcome, changed) = self.state.update(cx, |state, cx| {
            let view = self.view.read(cx);
            state.key(
                &*self.source,
                view,
                (self.rows, self.start.as_ref()),
                keystroke,
                from_field,
            )
        });
        match outcome {
            // Not the picker's key: it goes on to the field (a letter, Home, End), and the
            // picker stops nothing; rows that changed are drawn again.
            Outcome::Pass => {
                if changed {
                    self.view.update(cx, |_, cx| cx.notify());
                }
                false
            }
            Outcome::Moved => {
                self.view.update(cx, |_, cx| cx.notify());
                true
            }
            Outcome::Pick(pick) => {
                self.choose(pick, window, cx);
                true
            }
        }
    }

    /// A press on a drawn row.
    fn press(&self, drawn: &Drawn<S::Key>, window: &mut Window, cx: &mut App) {
        let pick = self.state.update(cx, |state, cx| {
            let view = self.view.read(cx);
            let changed = self.refresh_in(state, view);
            state.press(drawn, changed)
        });
        match pick {
            Some(pick) => self.choose(pick, window, cx),
            None => self.view.update(cx, |_, cx| cx.notify()),
        }
    }

    /// The one way a pick ends: the layer closes, then the caller's act runs. A refusal
    /// (`Answer::Refused`) keeps the words, the rows and the active row, opens the layer again
    /// with the keyboard in its search, and shows why.
    fn choose(&self, choice: Active<S::Key>, window: &mut Window, cx: &mut App) {
        if self.popup {
            close_open_popup(window, cx);
        }
        self.state.update(cx, |state, _| state.refused = None);
        let on_pick = self.on_pick.clone();
        let words = self.state.read(cx).words.clone();
        let answer = self.view.update(cx, |view, cx| {
            let pick = match choice {
                Active::Clear => Pick::Clear,
                Active::Create => Pick::Create(words.trim().to_owned()),
                Active::Row(key) => Pick::Row(key),
                Active::Alternate => {
                    if let Some((_, action)) = &self.alternate {
                        action(view, words.trim(), window, cx);
                    }
                    cx.notify();
                    return Answer::Took;
                }
            };
            let answer = on_pick.map_or(Answer::Took, |on_pick| {
                on_pick(view, pick, &words, window, cx)
            });
            cx.notify();
            answer
        });
        match answer {
            Answer::Deferred => {}
            Answer::Took => self.state.update(cx, |state, _| {
                state.was_open = false;
                state.close();
            }),
            Answer::Refused(why) => {
                self.state.update(cx, |state, _| state.refused = Some(why));
                // A popup opens again as it was; its search keeps the keyboard.
                if self.popup {
                    super::menu::open_popup(self.id.clone(), window, cx);
                }
                self.view.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// The rows in `range`: the optional rows, then the matches the source gives for the rest.
    fn rows(
        &self,
        range: Range<usize>,
        (clear, create, chosen): (
            &Option<SharedString>,
            &Option<SharedString>,
            Option<&Option<S::Key>>,
        ),
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let state = self.state.read(cx);
        let layout = state.layout;
        let active = state.list.active(layout.count());
        let words = state.words.trim().to_owned();
        let version = state.version;
        let matched: Range<usize> = {
            let lead = layout.lead();
            range.start.saturating_sub(lead).min(layout.matches)
                ..range.end.saturating_sub(lead).min(layout.matches)
        };
        let found = state
            .found
            .as_ref()
            .filter(|_| !matched.is_empty())
            .map(|found| {
                self.source
                    .rows(self.view.read(cx), &found.matches, matched.clone())
            })
            .unwrap_or_default();
        let mut found = found.into_iter();
        range
            .filter_map(|row| {
                let (id, choice, words, detail, checked, icon) = match layout.slot(row)? {
                    Slot::Clear => (
                        "clear".to_owned(),
                        Active::Clear,
                        clear.clone()?,
                        None,
                        chosen.is_some_and(Option::is_none),
                        None,
                    ),
                    Slot::Create => (
                        "create".to_owned(),
                        Active::Create,
                        SharedString::from(format!("{} “{words}”", create.clone()?)),
                        self.source.create_detail(self.view.read(cx), &words),
                        false,
                        Some(icons::ADD),
                    ),
                    Slot::Alternate => (
                        "alternate".to_owned(),
                        Active::Alternate,
                        self.alternate.as_ref()?.0.clone(),
                        None,
                        false,
                        Some(icons::ADD),
                    ),
                    Slot::Match(_) => {
                        let PickerRow { key, words, detail } = found.next()?;
                        let checked = chosen.and_then(Option::as_ref) == Some(&key);
                        let id = format!("row:{key:?}");
                        (
                            id,
                            Active::Row(key),
                            words,
                            detail,
                            checked,
                            self.source.row_icon(),
                        )
                    }
                };
                let drawn = Drawn { choice, version };
                Some(self.row(
                    drawn,
                    (id, words, detail),
                    (checked, icon),
                    active == Some(row),
                ))
            })
            .collect()
    }

    /// One row: its check or icon slot, its words, its detail.
    fn row(
        &self,
        drawn: Drawn<S::Key>,
        (id, words, detail): (String, SharedString, Option<Detail>),
        (checked, icon): (bool, Option<&'static str>),
        active: bool,
    ) -> AnyElement {
        let c = colors();
        let shown = detail.as_ref().map(|detail| detail.shown(&words));
        let name = match &shown {
            Some(shown) => format!("{words} · {shown}"),
            None => words.to_string(),
        };
        let mark = icon.or(checked.then_some(icons::OK));
        let mut title = super::text::one_line(Type::Body, c.text, words);
        let layout = if self.stacked {
            v_flex()
        } else {
            // Keep some room for the detail even after a long name.
            if detail.is_some() {
                title = title.flex_shrink_0().max_w(gpui::relative(0.7));
            }
            flex_row().items_baseline().gap(XS)
        };
        let detail = detail.zip(shown).map(|(detail, shown)| {
            match detail {
                Detail::Words(_) => super::text::one_line(Type::Small, c.muted, shown),
                Detail::Path(_) => super::text::path_line(Type::Small, c.muted, shown),
            }
            .min_w_0()
        });
        let press = self.clone();
        let item = Row::new(child(&self.id, &id), name.clone())
            .listed(super::list::Listed::made())
            .height(self.row_height)
            .selected(active)
            .on_click(move |_, window, cx| press.press(&drawn, window, cx))
            .child(
                div()
                    .w(ICON_SLOT - S)
                    .flex_none()
                    .children(mark.map(|mark| super::icon(mark, Type::Body, c.text))),
            )
            .child(layout.flex_1().min_w_0().child(title).children(detail));
        // Tests: the chosen row says so by its name, as a drop-down's checked item does.
        let item = if checked {
            target(item, format!("{name} (checked)"))
        } else {
            item
        };
        item.into_any_element()
    }
}

/// A picker's list for a host that keeps the words and the keys itself: the note editor's link
/// picker, whose words are those typed after `[[` in the note. No trigger and no search field:
/// the host gives the words (`set_words`), passes its keys (`key`) and draws the list in its own
/// layer (`list`). The same state, rows and identity rules as a [`Picker`]'s.
pub struct Hosted<V: 'static, S: PickerSource<V>> {
    part: Part<V, S>,
    name: SharedString,
    create: Option<SharedString>,
}

/// The selection and scroll belong to one search. Escape leaves its words
/// alone. Editing them offers suggestions again.
struct Suggestions<V: 'static, S: PickerSource<V>> {
    words: SharedString,
    picker: Option<Hosted<V, S>>,
}

fn dismiss<V: 'static, S: PickerSource<V>>(
    state: &Entity<Suggestions<V, S>>,
    window: &mut Window,
    cx: &mut App,
) {
    state.update(cx, |state, _| state.picker = None);
    window.refresh();
}

impl<V: 'static, S: PickerSource<V>> Clone for Hosted<V, S> {
    fn clone(&self) -> Self {
        Self {
            part: self.part.clone(),
            name: self.name.clone(),
            create: self.create.clone(),
        }
    }
}

impl<V: 'static, S: PickerSource<V>> Hosted<V, S> {
    /// A list named `name` over `source`, read from `view`. `create`: the verb of a row that makes
    /// a new object of the words (`Create`).
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        (source, view): (S, Entity<V>),
        create: Option<SharedString>,
        on_pick: impl Fn(&mut V, Pick<S::Key>, &mut Window, &mut Context<V>) -> Answer + 'static,
        cx: &mut App,
    ) -> Self {
        Self::with_search_words(
            id,
            name,
            (source, view),
            create,
            move |view, pick, _, window, cx| on_pick(view, pick, window, cx),
            cx,
        )
    }

    /// Give a deferred action the original spelling before the list closes.
    pub fn with_search_words(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        (source, view): (S, Entity<V>),
        create: Option<SharedString>,
        on_pick: impl Fn(&mut V, Pick<S::Key>, &str, &mut Window, &mut Context<V>) -> Answer + 'static,
        cx: &mut App,
    ) -> Self {
        Self {
            part: Part {
                id: id.into(),
                source: Rc::new(source),
                view,
                state: cx.new(|_| PickerState::default()),
                rows: Rows {
                    clear: false,
                    create: create.is_some(),
                    alternate: false,
                },
                start: None,
                on_pick: Some(Rc::new(on_pick)),
                alternate: None,
                row_height: Density::Read.control(),
                stacked: false,
                popup: false,
            },
            name: name.into(),
            create,
        }
    }

    /// Offer a second action on the current words whenever Create is available.
    pub fn create_alternate(
        mut self,
        label: impl Into<SharedString>,
        action: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.part.rows.alternate = true;
        self.part.alternate = Some((label.into(), Rc::new(action)));
        self
    }

    /// Attach a picker below an existing search field. The field keeps its
    /// results and typing history. Build the picker only when the words change.
    pub(crate) fn suggestions(
        id: ElementId,
        (field, input): (Div, SearchEdit),
        width: Pixels,
        make: impl FnOnce(&SearchEdit, &mut App) -> Self,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        if !input.focused(window, cx) || super::menu::any_open(window, cx) {
            return field;
        }
        let kept = window.use_keyed_state(id.clone(), cx, |_, _| Suggestions {
            words: SharedString::default(),
            picker: None,
        });
        if kept.read(cx).words != input.words {
            let picker = make(&input, cx);
            kept.update(cx, |state, _| {
                state.words = input.words.clone();
                state.picker = Some(picker);
            });
        }
        let Some(picker) = kept.read(cx).picker.clone() else {
            return field;
        };
        let content = picker
            .list(cx)
            .unwrap_or_else(|| super::secondary_text("No matching values.").into_any_element());
        // The field retains its keyboard while the choices are open. Take
        // list keys before its own results and Escape before its parent.
        let keys = kept.clone();
        let field = field
            .key_context("FilledSearch")
            .capture_key_down(move |event, window, cx| {
                if input.composing(cx) || event.keystroke.modifiers.modified() {
                    return;
                }
                if event.keystroke.key == "escape" {
                    dismiss(&keys, window, cx);
                    cx.stop_propagation();
                } else if picker.key(&event.keystroke, window, cx) || event.keystroke.key == "enter"
                {
                    cx.stop_propagation();
                }
            });
        super::layer::attach(
            field,
            &child(&id, "choices"),
            true,
            move |widest, tallest| {
                let layer = super::raised()
                    .id(child(&id, "layer"))
                    .relative()
                    .occlude()
                    .w(width.min(widest))
                    .max_h(tallest)
                    .overflow_hidden()
                    .p(XS)
                    // Keep focus in the field before the list can take it on press.
                    // Losing focus would hide the row before its click on release.
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .child(content)
                    .child(super::menu::dismiss_outside(move |window, cx| {
                        dismiss(&kept, window, cx)
                    }));
                super::surface::raised(layer).into_any_element()
            },
        )
    }

    /// Give a destination or template the full row width below its action.
    pub fn stacked(mut self) -> Self {
        self.part.stacked = true;
        self.part.row_height = Density::Glance.row();
        self
    }

    /// Short, single-line commands that must fit under the caret.
    pub fn compact(mut self) -> Self {
        self.part.row_height = MIN_TARGET;
        self
    }

    /// Let Up and Down move between the first and last matching rows.
    pub fn wrap_arrows(self, cx: &mut App) -> Self {
        self.part
            .state
            .update(cx, |state, _| state.list.wrap_arrows = true);
        self
    }

    /// The words the rows hold, as the host has them now. The matches follow at the next key or
    /// draw, once for each change.
    pub fn set_words(&self, words: &str, cx: &mut App) {
        self.part.state.update(cx, |state, _| {
            if state.words != words {
                state.refused = None;
                words.clone_into(&mut state.words);
            }
        });
    }

    /// The words the rows hold now.
    pub fn words(&self, cx: &App) -> String {
        self.part.state.read(cx).words.clone()
    }

    /// After drawing the list, whether Enter has an active choice.
    pub(super) fn has_active(&self, cx: &App) -> bool {
        self.part.state.read(cx).active.is_some()
    }

    /// A search field for the words, for a host whose words are not typed in place (Ctrl+K on
    /// selected words in a note: the DM may search other words than the link shows). Up, Down,
    /// Page Up, Page Down and Enter act in the list; `focus`: it takes the keyboard now.
    pub fn field(&self, search_name: &str, focus: bool, cx: &mut App) -> AnyElement {
        self.hosted_field(search_name, focus, true, |_, _| {}, cx)
    }

    /// A host can keep the entry being named when the layer goes away.
    pub(crate) fn hosted_field(
        &self,
        search_name: &str,
        focus: bool,
        search: bool,
        changed: impl Fn(&str, &mut App) + 'static,
        cx: &mut App,
    ) -> AnyElement {
        let words = self.part.state.read(cx).words.clone();
        let (field_state, field_view) = (self.part.state.clone(), self.part.view.clone());
        let keys = self.part.clone();
        let field = TextField::new(child(&self.part.id, "search"), words);
        let field = if search {
            field.search()
        } else {
            field.clearable(child(&self.part.id, "clear"), "Discard name")
        };
        field
            .placeholder(format!("{search_name}…"))
            .name(search_name.to_owned())
            .focus(focus)
            .on_change(move |words: &str, _, cx| {
                field_state.update(cx, |state, _| {
                    state.refused = None;
                    words.clone_into(&mut state.words);
                });
                field_view.update(cx, |_, cx| cx.notify());
                changed(words, cx);
            })
            .list_keys(move |event, window, cx| keys.key(event, true, window, cx))
            .into_any_element()
    }

    /// A key the host passes (Up, Down, Page Up, Page Down, Enter): true when the list took it.
    /// Enter picks the active row.
    pub fn key(&self, keystroke: &gpui::Keystroke, window: &mut Window, cx: &mut App) -> bool {
        self.part.keystroke(keystroke, true, window, cx)
    }

    /// The rows the words match now (tests, and the host's empty state).
    pub fn count(&self, cx: &mut App) -> usize {
        self.part.state.update(cx, |state, cx| {
            let view = self.part.view.read(cx);
            self.part.refresh_in(state, view);
            state.layout.count()
        })
    }

    /// The list, as the words find it now: the rows in view, with why the last pick was refused
    /// over them (`Answer::Refused`); `None` when neither shows.
    pub fn list(&self, cx: &mut App) -> Option<AnyElement> {
        let count = self.count(cx);
        let refused = self
            .part
            .state
            .read(cx)
            .refused
            .clone()
            .map(super::menu::blocked_reason);
        if count == 0 {
            return refused;
        }
        let rows = self.part.clone();
        let keys = self.part.clone();
        let create = self.create.clone();
        let list = self.part.state.read(cx).list.draw(
            child(&self.part.id, "list"),
            format!("{} choices", self.name),
            self.part.row_height,
            // Compact commands can show one more row in the same height.
            (
                count,
                (Density::Read.control() * PAGE as f32 / self.part.row_height) as usize,
            ),
            move |range, _, cx| rows.rows(range, (&None, &create, None), cx),
            move |event, window, cx| keys.key(event, false, window, cx),
        );
        Some(match refused {
            Some(refused) => super::v_flex()
                .child(refused)
                .child(list)
                .into_any_element(),
            None => list,
        })
    }
}

/// An element id under the picker's.
fn child(id: &ElementId, part: &str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.to_owned().into())
}

#[cfg(test)]
mod tests {
    use super::{Active, Drawn, Layout, Outcome, PickerRow, PickerSource, PickerState, Rows, Slot};
    use std::ops::Range;

    /// A source of names, by their places; its revision is its count.
    struct Names;

    impl PickerSource<Vec<&'static str>> for Names {
        type Key = usize;
        type Matches = Vec<usize>;
        type Revision = usize;

        fn revision(&self, view: &Vec<&'static str>) -> usize {
            view.len()
        }

        fn find(&self, view: &Vec<&'static str>, words: &str) -> Vec<usize> {
            (0..view.len())
                .filter(|&at| view[at].to_lowercase().contains(words))
                .collect()
        }

        fn count(&self, matches: &Vec<usize>) -> usize {
            matches.len()
        }

        fn ranked(&self, _: &Self::Matches) -> bool {
            true
        }

        fn preselect(
            &self,
            view: &Vec<&'static str>,
            matches: &Vec<usize>,
            words: &str,
            _: bool,
        ) -> Option<usize> {
            let mut exact = matches
                .iter()
                .enumerate()
                .filter(|&(_, &at)| view[at].eq_ignore_ascii_case(words));
            let first = exact.next().map_or(0, |(row, _)| row);
            exact.next().is_none().then_some(first)
        }

        fn rows(
            &self,
            view: &Vec<&'static str>,
            matches: &Vec<usize>,
            range: Range<usize>,
        ) -> Vec<PickerRow<usize>> {
            matches[range.start.min(matches.len())..range.end.min(matches.len())]
                .iter()
                .map(|&key| PickerRow {
                    key,
                    words: view[key].into(),
                    detail: None,
                })
                .collect()
        }

        fn position(
            &self,
            _: &Vec<&'static str>,
            matches: &Vec<usize>,
            key: &usize,
        ) -> Option<usize> {
            matches.iter().position(|at| at == key)
        }
    }

    const ROWS: Rows = Rows {
        clear: true,
        create: true,
        alternate: false,
    };

    fn key(text: &'static str) -> gpui::Keystroke {
        gpui::Keystroke::parse(text).unwrap()
    }

    /// Review 1115 (1): a press acts on the row it was drawn from, by its key, and only on the
    /// results it was drawn from. The DM changes the words and presses Down before a frame
    /// (Down makes the results again); a press on a row of the earlier draw then picks nothing,
    /// though another object now has that row's place.
    #[test]
    fn a_press_picks_only_the_row_it_drew_from_the_results_it_drew() {
        let view = vec!["Bridge Ambush", "Ambush Point", "Fight 2"];
        let mut state = PickerState::<usize, Vec<usize>, usize> {
            words: "bridge".into(),
            ..PickerState::default()
        };
        state.refresh(&Names, &view, ROWS, None);
        // The draw starts with Bridge Ambush (key 0), followed by Clear and Create.
        let drawn = Drawn {
            choice: Active::Row(0),
            version: state.version,
        };
        assert_eq!(state.press(&drawn, false), Some(Active::Row(0)));
        state.words = "point".into();
        let (outcome, changed) = state.key(&Names, &view, (ROWS, None), &key("down"), true);
        assert!(
            changed && outcome == Outcome::Moved,
            "Down made the results again"
        );
        let changed = state.refresh(&Names, &view, ROWS, None);
        assert_eq!(
            state.press(&drawn, changed),
            None,
            "a row of the earlier results picks nothing"
        );
    }

    /// Review 1115 (2b): a letter typed before the last edit is drawn goes on to the field. The
    /// rows agree again, and the key is not the picker's.
    #[test]
    fn a_letter_typed_before_a_frame_is_the_fields() {
        let view = vec!["Bridge Ambush", "Ambush Point"];
        let mut state = PickerState::<usize, Vec<usize>, usize>::default();
        state.refresh(&Names, &view, ROWS, None);
        state.words = "a".into();
        let (outcome, changed) = state.key(&Names, &view, (ROWS, None), &key("m"), true);
        assert!(changed, "the words changed since the last draw");
        assert_eq!(outcome, Outcome::Pass, "the letter goes on to the field");
        let (outcome, _) = state.key(&Names, &view, (ROWS, None), &key("home"), true);
        assert_eq!(outcome, Outcome::Pass, "Home moves the field's caret");
    }

    #[test]
    fn refreshing_picker_choices_keeps_the_scroll_position() {
        let mut view = vec!["Bridge"; 30];
        let mut state = PickerState::default();
        state.refresh(&Names, &view, ROWS, Some(&Active::Row(29)));
        let scroll = state.list.scroll().clone();
        let request = || {
            scroll
                .0
                .borrow_mut()
                .deferred_scroll_to_item
                .take()
                .map(|item| item.item_index)
        };
        assert_eq!(
            request(),
            Some(30),
            "opening reveals the choice after Clear"
        );

        view.push("Ferry");
        assert!(state.refresh(&Names, &view, ROWS, None));
        assert_eq!(request(), None, "a refresh leaves the view alone");
        assert_eq!(state.active, Some(Active::Row(29)));
        state.words = "ferry".into();
        state.refresh(&Names, &view, ROWS, None);
        assert_eq!(request(), Some(0), "a new search reveals the first match");

        // The next key can arrive before a draw. Only a deliberate choice
        // survives a revision, even when it has the same row number as before.
        state.words = "Gate".into();
        state.refresh(&Names, &view, ROWS, None);
        assert_eq!(state.active, Some(Active::Create));
        view.push("East Gate");
        state.refresh(&Names, &view, ROWS, None);
        assert_eq!(
            state.active,
            Some(Active::Row(31)),
            "the old Create is gone"
        );
        view.push("Gate");
        let enter = |state: &mut PickerState<usize, Vec<usize>, usize>,
                     view: &Vec<&'static str>| {
            state.key(&Names, view, (ROWS, None), &key("enter"), true).0
        };
        assert_eq!(enter(&mut state, &view), Outcome::Pick(Active::Row(32)));
        view.push("Gate");
        assert_eq!(
            enter(&mut state, &view),
            Outcome::Pass,
            "two exact names require a choice"
        );
        state.key(&Names, &view, (ROWS, None), &key("down"), true);
        view.push("West Gate");
        assert_eq!(enter(&mut state, &view), Outcome::Pick(Active::Row(31)));
    }

    #[test]
    fn matches_precede_clear_and_create_when_typing_a_name() {
        let layout = Layout {
            clear: true,
            create: true,
            alternate: false,
            matches: 3,
        };
        assert_eq!(layout.count(), 5);
        let slots: Vec<_> = (0..6).map(|row| layout.slot(row)).collect();
        assert_eq!(
            slots,
            [
                Some(Slot::Match(0)),
                Some(Slot::Match(1)),
                Some(Slot::Match(2)),
                Some(Slot::Clear),
                Some(Slot::Create),
                None
            ]
        );
        for row in 0..5 {
            assert_eq!(layout.row(layout.slot(row).unwrap()), Some(row));
        }
        let plain = Layout {
            clear: false,
            create: true,
            alternate: false,
            matches: 1,
        };
        assert_eq!(plain.slot(0), Some(Slot::Match(0)));
        assert_eq!(plain.slot(1), Some(Slot::Create));
        assert_eq!(plain.row(Slot::Clear), None);

        let mut state = PickerState {
            words: "Rook".into(),
            ..PickerState::default()
        };
        let rows = Rows {
            alternate: true,
            ..ROWS
        };
        let names = vec!["Mara"];
        state.refresh(&Names, &names, rows, None);
        assert_eq!(state.active, Some(Active::Create));
        state.key(&Names, &names, (rows, None), &key("down"), true);
        assert_eq!(
            state
                .key(&Names, &names, (rows, None), &key("enter"), true)
                .0,
            Outcome::Pick(Active::Alternate)
        );
        state.words.clear();
        state.refresh(&Names, &names, rows, None);
        assert_eq!(state.layout.row(Slot::Alternate), None);
    }
}
