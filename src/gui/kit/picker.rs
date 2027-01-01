use super::field::SearchEdit;
use super::markdown::select::CutHint;
pub use super::menu::open_popup as open;
use super::menu::{ChoiceFrame, close_open_popup, is_open, open_from};
use super::{KeyList, ListCommand, Row, TextField, child, target};
use crate::gui::icons;
use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, ICON_SLOT, MIN_TARGET, S, Type, TypeFace, XS, colors,
};
use crate::matching::choices::{ChoiceDetail, ChoiceList, ChoiceRow, Found as ChoiceMatches};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window, div, px,
};
use std::ops::Range;
use std::rc::Rc;

pub const PAGE: usize = 8;

const MIN_WIDTH: Pixels = px(240.0);
const GROUP_WIDTH: Pixels = px(64.0);
const COMMAND_WIDTH: Pixels = px(128.0);
/// What stays of a long title beside its suffix.
const SUFFIXED_TITLE: Pixels = px(48.0);
/// A folder shares the second line with its facts.
const FOLDER_SHARE: f32 = 0.6;
/// The widest a name can be when a detail shares its line.
const TITLE_SHARE: f32 = 0.7;

/// A key that names one object in a view. A row number can point to a different object
/// after a sync. The view can supply keys from its own data model.
pub trait Identity<V>: Clone + PartialEq + std::fmt::Debug + 'static {}

impl<V> Identity<V> for uuid::Uuid {}
impl<V> Identity<V> for String {}
/// The generation of its index, and the value.
impl<V> Identity<V> for (u64, String) {}
impl<V> Identity<V> for crate::world::WorldType {}

pub trait PickerSource<V>: 'static {
    type Key: Identity<V>;
    type Matches: 'static;
    type Revision: Clone + PartialEq + 'static;

    fn revision(&self, view: &V) -> Self::Revision;

    fn row_icon(&self, _: &V, _: &Self::Key) -> Option<&'static str> {
        None
    }

    fn find(&self, view: &V, words: &str) -> Self::Matches;

    fn count(&self, matches: &Self::Matches) -> usize;

    fn preselect(&self, _: &V, _: &Self::Matches, _: &str) -> Option<usize> {
        Some(0)
    }

    /// The first match that starts with the typed words.
    fn starting(&self, view: &V, matches: &Self::Matches, words: &str) -> Option<usize> {
        let rows = self.rows(view, matches, 0..self.count(matches));
        let mut rows = rows.iter();
        rows.position(|row| row.words.to_lowercase().starts_with(words))
    }

    /// The rows are suggestions before any word is typed, so one of them is active.
    fn suggests(&self, _: &V) -> bool {
        false
    }

    fn ranked(&self, _: &Self::Matches) -> bool {
        false
    }

    /// The first match of the second part of the list, and the heading over that part.
    fn second_part(&self, _: &Self::Matches) -> Option<(usize, &'static str)> {
        None
    }

    fn allow_create(&self, _: &V, _: &Self::Matches, _: &str) -> bool {
        true
    }

    fn create_detail(&self, _: &V, _: &str) -> Option<Detail> {
        None
    }

    /// A filtered list can have no choice even though a note matches. Name the missing kind
    /// above the new file without disabling Create.
    fn no_match_for_create(&self, _: &Self::Matches) -> Option<&'static str> {
        None
    }

    /// The detail of the other ways to create, in the order that the picker got them.
    fn alternate_detail(&self, _: &V, _way: usize, _words: &str) -> Option<Detail> {
        None
    }

    /// Why the typed name can be no choice, when no row shows it. With `creates`, also why the
    /// usual new choice cannot have it. The line takes the place of the command that makes one. The
    /// second way to create stays.
    fn unusable(
        &self,
        _view: &V,
        _: &Self::Matches,
        _name: &str,
        _creates: bool,
    ) -> Option<SharedString> {
        None
    }

    fn rows(
        &self,
        view: &V,
        matches: &Self::Matches,
        range: Range<usize>,
    ) -> Vec<PickerRow<Self::Key>>;

    /// What stands at the two sides of a row of `Picker::wide_rows`.
    fn sides(&self, _: &V, _: &Self::Matches, _row: usize) -> Sides {
        Sides::default()
    }

    fn position(&self, view: &V, matches: &Self::Matches, key: &Self::Key) -> Option<usize>;
}

#[derive(Default)]
pub struct Sides {
    /// The label in the left column where a group of rows starts, and no words on its other rows.
    /// It is a column and not a heading line, so that no row moves while the search changes.
    pub group: Option<SharedString>,
    /// Short facts at the right edge, the last one in a column of its own.
    pub facts: Vec<SharedString>,
}

#[derive(Clone)]
pub struct PickerRow<K> {
    pub key: K,
    pub words: SharedString,
    pub detail: Option<Detail>,
}

impl<K> PickerRow<K> {
    /// Include the suffix in the searchable and accessible name.
    pub fn title(&self) -> String {
        match &self.detail {
            Some(Detail::Suffix(end, _)) => format!("{} {end}", self.words),
            _ => self.words.to_string(),
        }
    }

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

type ReadChoices<V, K, R> = fn(&V) -> Option<(R, &ChoiceList<K>)>;
type Preview = dyn Fn(&str) -> Detail;

pub struct Indexed<V, K, R> {
    read: ReadChoices<V, K, R>,
    exclude: Option<K>,
    place_label: Option<&'static str>,
    icon: Option<&'static str>,
    row_at: Option<fn(&V, usize) -> PickerRow<K>>,
    unusable: Option<fn(&str) -> Option<String>>,
    preview: Option<Box<Preview>>,
}

impl<V, K, R> Indexed<V, K, R> {
    pub fn new(read: ReadChoices<V, K, R>) -> Self {
        Self {
            read,
            exclude: None,
            place_label: None,
            icon: None,
            row_at: None,
            unusable: None,
            preview: None,
        }
    }

    pub fn excluding(mut self, key: K) -> Self {
        self.exclude = Some(key);
        self
    }

    properties! { place_label(&'static str), icon(&'static str), row_at(fn(&V, usize) -> PickerRow<K>), }

    properties! {
        /// Why a typed name can be no new choice.
        unusable(fn(&str) -> Option<String>),
    }

    pub fn preview(mut self, preview: impl Fn(&str) -> Detail + 'static) -> Self {
        self.preview = Some(Box::new(preview));
        self
    }
}

impl<V: 'static, K, R> PickerSource<V> for Indexed<V, K, R>
where
    K: Identity<V> + Eq + std::hash::Hash,
    R: Clone + PartialEq + 'static,
{
    type Key = K;
    type Matches = Option<ChoiceMatches>;
    type Revision = Option<R>;

    fn revision(&self, view: &V) -> Option<R> {
        (self.read)(view).map(|(revision, _)| revision)
    }

    fn row_icon(&self, _: &V, _: &K) -> Option<&'static str> {
        self.icon
    }

    fn find(&self, view: &V, words: &str) -> Self::Matches {
        let (_, list) = (self.read)(view)?;
        Some(list.find(words, self.exclude.as_slice()))
    }

    fn count(&self, found: &Self::Matches) -> usize {
        found.as_ref().map_or(0, ChoiceMatches::len)
    }

    fn starting(&self, view: &V, found: &Self::Matches, words: &str) -> Option<usize> {
        let (_, list) = (self.read)(view)?;
        list.starting(found.as_ref()?, words)
    }

    fn create_detail(&self, _: &V, words: &str) -> Option<Detail> {
        self.preview.as_ref().map(|preview| preview(words))
    }

    fn unusable(
        &self,
        _: &V,
        _: &Self::Matches,
        name: &str,
        creates: bool,
    ) -> Option<SharedString> {
        let why = self.unusable.filter(|_| creates)?;
        Some(why(name)?.into())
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

#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    Words(SharedString),
    Path(SharedString),
    /// Shorten the file first, then the characters shared at both ends of the key.
    FileKey {
        file: SharedString,
        key: SharedString,
        differences: Vec<usize>,
    },
    /// The folder of a file whose name another file has, and then its facts. The end of the folder
    /// stays visible.
    PathThen(SharedString, SharedString),
    /// The suffix distinguishes equal titles. Keep it visible when the title is cut.
    Suffix(SharedString, Option<SharedString>),
}

impl Detail {
    fn shown(&self, words: &str) -> Option<SharedString> {
        Some(match self {
            Self::Suffix(_, words) => words.clone()?,
            Self::Words(detail) => detail.clone(),
            Self::Path(path) => Self::folder(path, words),
            Self::FileKey { file, key, .. } => format!("{file} · {key}").into(),
            Self::PathThen(path, facts) => {
                format!("{} · {facts}", Self::folder(path, words)).into()
            }
        })
    }

    fn folder(path: &SharedString, words: &str) -> SharedString {
        match crate::design::layout::picker_folder(path, words) {
            Some(folder) => SharedString::from(folder.to_owned()),
            None => path.clone(),
        }
    }
}

/// Keep the words that differ, and the first and last words when they fit.
/// In a key without word breaks keep a few letters at each difference.
fn short_key(key: &str, differences: &[usize], fits: impl Fn(&str) -> bool) -> Option<String> {
    // The standard middle ellipsis already keeps a short prefix or number at the end.
    if !differences.iter().any(|&at| at > 4 && at + 4 < key.len()) || fits(key) {
        return None;
    }
    let cut = |ends: bool, words: bool| {
        let mut shown = String::new();
        let mut end = 0;
        let marks = ends
            .then_some(0)
            .into_iter()
            .chain(differences.iter().copied())
            .chain(ends.then_some(key.len() - 1));
        for mark in marks {
            let at = key.floor_char_boundary(mark);
            let (left, right) = if words {
                let sep = ['-', '_'];
                let next = key.ceil_char_boundary(at + 1);
                let left = key[..next].rfind(sep).map_or(0, |p| (p + 1).min(at));
                let right = key[next..].find(sep).map_or(key.len(), |p| next + p);
                (left, right)
            } else {
                (
                    key.floor_char_boundary(at.saturating_sub(1)),
                    key.ceil_char_boundary(at + 3),
                )
            };
            if left > end {
                shown.push('…');
            }
            if right > end {
                shown.push_str(&key[left.max(end)..right]);
                end = right;
            }
        }
        if end < key.len() {
            shown.push('…');
        }
        shown
    };
    for ends in [true, false] {
        let words = cut(ends, true);
        if fits(&words) {
            return Some(words);
        }
    }
    Some(cut(true, false))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick<K> {
    Row(K),
    Clear,
    Create(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Took,
    Deferred,
    Refused(SharedString),
}

type OnPick<V, K> = Rc<dyn Fn(&mut V, Pick<K>, &str, &mut Window, &mut Context<V>) -> Answer>;
type Act<V> = Rc<dyn Fn(&mut V, &str, &mut Window, &mut Context<V>)>;

/// Another way to make a new choice than the usual one.
struct Alternate<V> {
    label: SharedString,
    /// The label ends with the typed name.
    named: bool,
    act: Act<V>,
}

impl<V> Alternate<V> {
    fn new(
        (label, named): (SharedString, bool),
        act: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let act = Rc::new(act);
        Self { label, named, act }
    }
}

/// What a row holds. With the density it gives the height of the row, see `Choices::row_height`.
#[derive(Clone, Copy, PartialEq)]
enum RowForm {
    Line,
    /// Fill the free height. Put the facts beside the name or below it.
    Wide,
    Stacked,
    TwoLines,
    Command,
}

enum DetailHint {
    Choice { focused: bool },
    Title { after: Pixels, focused: bool },
    FileKey { width: Pixels, focused: bool },
}

/// The host knows whether the object with this name appears in the list.
pub enum Proposal {
    Create(String),
    Listed,
    Blocked(String),
}

type CreateAs<V> = fn(&V, &str) -> Proposal;

/// What a list of choices offers, and what a choice does.
struct Choices<V: 'static, S: PickerSource<V>> {
    id: ElementId,
    name: SharedString,
    source: S,
    view: Entity<V>,
    clear: Option<SharedString>,
    removal: Option<SharedString>,
    create: Option<SharedString>,
    create_as: Option<CreateAs<V>>,
    alternates: Vec<Alternate<V>>,
    start: Option<Active<S::Key>>,
    on_pick: Option<OnPick<V, S::Key>>,
    density: Density,
    form: RowForm,
    popup: bool,
}

impl<V: 'static, S: PickerSource<V>> Choices<V, S> {
    fn new(id: ElementId, name: SharedString, source: S, view: Entity<V>) -> Self {
        Self {
            id,
            name,
            source,
            view,
            clear: None,
            removal: None,
            create: None,
            create_as: None,
            alternates: Vec::new(),
            start: None,
            on_pick: None,
            density: Density::Read,
            form: RowForm::Line,
            popup: false,
        }
    }

    fn row_height(&self) -> Pixels {
        match self.form {
            RowForm::Line | RowForm::Wide => self.density.control(),
            RowForm::TwoLines => Density::Glance.row(),
            RowForm::Stacked => Density::Glance.row() + S,
            RowForm::Command => MIN_TARGET,
        }
    }
}

enum PickerValue {
    Shown(AnyElement),
    Field(Box<TextField>),
}

#[derive(IntoElement)]
pub struct Picker<V: 'static, S: PickerSource<V>> {
    frame: ChoiceFrame,
    choices: Choices<V, S>,
    search_name: SharedString,
    search_heading: Option<SharedString>,
    initial_search: SharedString,
    open_search: bool,
    choices_width: Option<Pixels>,
    value: Option<(PickerValue, super::Button)>,
}

impl<V: 'static, S: PickerSource<V>> Picker<V, S> {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        source: S,
        cx: &Context<V>,
    ) -> Self {
        let (id, name) = (id.into(), name.into());
        Self {
            search_name: format!("Find in {name}").into(),
            search_heading: None,
            initial_search: SharedString::default(),
            open_search: false,
            frame: ChoiceFrame::new(id.clone(), name.clone()),
            choices: Choices::new(id, name, source, cx.entity()),
            choices_width: None,
            value: None,
        }
    }

    /// The value stands as text, and `change` opens the choices under it.
    pub fn on_value(mut self, value: impl IntoElement, change: super::Button) -> Self {
        self.value = Some((PickerValue::Shown(value.into_any_element()), change));
        self
    }

    /// The editable field supplies the filter. The arrow opens just the list.
    pub fn in_field(mut self, field: TextField, filter: impl Into<SharedString>) -> Self {
        let mut change = super::IconButton::new(
            (self.frame.id.clone(), "open"),
            icons::DOWN,
            format!("Suggestions for {}", self.frame.name),
        );
        if field.has_warning() {
            change = change.warning_below();
        }
        self.value = Some((PickerValue::Field(Box::new(field)), change));
        self.initial_search = filter.into();
        // The layer already takes the field's width, even near the right edge.
        self.choices_width.get_or_insert(px(0.));
        self
    }

    pub fn chosen(mut self, words: impl Into<SharedString>, key: Option<S::Key>) -> Self {
        self.frame.words = Some(words.into());
        self.choices.start = key.map(Active::Row);
        self
    }

    // `clear` is a choice like the others, such as `No session`. `removal` takes the value away:
    // give it only while there is one.
    properties! { in choices: clear(text), removal(reason), create(text), }

    properties! { in frame:
        placeholder(impl Into<SharedString>), blocked(reason), shortcut(text), one_line, focus(bool),
        width(Pixels),
    }

    pub fn create_alternate(
        mut self,
        label: impl Into<SharedString>,
        action: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let made = Alternate::new((label.into(), false), action);
        self.choices.alternates.push(made);
        self
    }

    pub fn density(mut self, density: Density) -> Self {
        self.frame.density = density;
        self.choices.density = density;
        self
    }

    pub fn title(mut self) -> Self {
        self.frame.ty = Type::Title;
        self
    }

    properties! {
        search_name(impl Into<SharedString>),
        /// Name the subject when the choices can cover it.
        search_heading(text),
        initial_search(impl Into<SharedString>),
        /// Give the search the keyboard as its form opens. Escape returns to this choice.
        open_search(bool),
    }

    /// Choices of two lines.
    pub fn choices_width(mut self, width: Pixels) -> Self {
        self.choices_width = Some(width);
        self.choices.form = RowForm::TwoLines;
        self
    }

    /// Choices of one line with their `sides`, as many as the free height gives.
    pub fn wide_rows(mut self, width: Pixels) -> Self {
        self.choices_width = Some(width);
        self.choices.form = RowForm::Wide;
        self
    }

    /// As in `wide_rows`, with the facts and any detail on a second line in a narrow pane.
    pub fn stacked_rows(mut self, width: Pixels) -> Self {
        self.choices_width = Some(width);
        self.choices.form = RowForm::Stacked;
        self
    }

    pub fn on_pick(
        self,
        handler: impl Fn(&mut V, Pick<S::Key>, &mut Window, &mut Context<V>) -> Answer + 'static,
    ) -> Self {
        self.on_search_pick(move |view, pick, _, window, cx| handler(view, pick, window, cx))
    }

    pub fn on_search_pick(
        mut self,
        handler: impl Fn(&mut V, Pick<S::Key>, &str, &mut Window, &mut Context<V>) -> Answer + 'static,
    ) -> Self {
        self.choices.on_pick = Some(Rc::new(handler));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Active<K> {
    Clear,
    Create,
    Alternate(usize),
    Removal,
    Row(K),
}

impl<K> Active<K> {
    fn row<T>(&self, row: impl FnOnce(&K) -> Option<T>) -> Option<Active<T>> {
        Some(match self {
            Self::Clear => Active::Clear,
            Self::Create => Active::Create,
            Self::Alternate(way) => Active::Alternate(*way),
            Self::Removal => Active::Removal,
            Self::Row(key) => Active::Row(row(key)?),
        })
    }
}

type Slot = Active<usize>;
type Choice<K> = (PickerRow<Active<K>>, Option<&'static str>);

/// The rows: Clear while the typed words start it, the matches, the ways to make a new choice, then the
/// removal of the value.
#[derive(Clone, Copy, Debug, Default)]
struct Layout {
    lead: usize,
    matches: usize,
    /// The matches before the heading of the second part.
    first_part: Option<usize>,
    create: bool,
    alternates: usize,
    /// The last row takes the value away. It stands under the list, which scrolls.
    removal: bool,
}

impl Layout {
    fn new(clear: bool, create: bool, alternates: usize, matches: usize) -> Self {
        Self {
            lead: usize::from(clear),
            matches,
            first_part: None,
            create,
            alternates,
            removal: false,
        }
    }

    fn removal(mut self, removal: bool) -> Self {
        self.removal = removal;
        self
    }

    /// Only a list with both parts has a heading, so it has a choice on each side.
    fn second_part(mut self, start: Option<usize>) -> Self {
        self.first_part = start.filter(|&at| at > 0 && at < self.matches);
        self
    }

    fn heading(&self) -> Option<usize> {
        self.first_part.map(|at| self.lead + at)
    }

    /// The rows of the list, without the removal under it.
    fn listed(&self) -> usize {
        let made = usize::from(self.create) + self.alternates;
        self.lead + self.matches + usize::from(self.first_part.is_some()) + made
    }

    fn count(&self) -> usize {
        self.listed() + usize::from(self.removal)
    }

    /// The row without the heading before it.
    fn choice(&self, row: usize) -> usize {
        row - usize::from(self.heading().is_some_and(|heading| heading < row))
    }

    fn slot(&self, row: usize) -> Option<Slot> {
        if self.heading() == Some(row) {
            return None;
        }
        if self.removal && row == self.listed() {
            return Some(Slot::Removal);
        }
        let Some(at) = self.choice(row).checked_sub(self.lead) else {
            return Some(Slot::Clear);
        };
        match at.checked_sub(self.matches) {
            None => Some(Slot::Row(at)),
            Some(0) if self.create => Some(Slot::Create),
            Some(at) => {
                let way = at - usize::from(self.create);
                (way < self.alternates).then_some(Slot::Alternate(way))
            }
        }
    }

    fn row(&self, slot: Slot) -> Option<usize> {
        let row = match slot {
            Slot::Clear => 0,
            Slot::Row(at) => self.lead + at,
            Slot::Create => self.lead + self.matches,
            Slot::Alternate(way) => self.lead + self.matches + usize::from(self.create) + way,
            Slot::Removal => return self.removal.then(|| self.listed()),
        };
        let row = row + usize::from(self.heading().is_some_and(|heading| heading <= row));
        (self.slot(row) == Some(slot)).then_some(row)
    }
}

fn row_padding() -> Pixels {
    S * 2. + ICON_SLOT
}

/// Room beside the title and detail. Leave space for the mark and for a scroll bar.
fn row_inset() -> Pixels {
    FOCUS_WIDTH * 2. + crate::gui::theme::SCROLL_BAR_WIDTH + row_padding()
}

struct Found<M, R> {
    revision: R,
    words: String,
    matches: M,
    unusable: Option<SharedString>,
    creation: Option<Detail>,
    proposed: Option<String>,
}

struct PickerState<V, S: PickerSource<V>> {
    words: String,
    found: Option<Found<S::Matches, S::Revision>>,
    layout: Layout,
    list: KeyList,
    active: Option<Active<S::Key>>,
    refused: Option<SharedString>,
}

impl<V, S: PickerSource<V>> Default for PickerState<V, S> {
    fn default() -> Self {
        Self {
            words: String::new(),
            found: None,
            layout: Layout::default(),
            list: KeyList::default(),
            active: None,
            refused: None,
        }
    }
}

impl<V, S: PickerSource<V>> PickerState<V, S> {
    fn creation_name(&self) -> &str {
        self.found
            .as_ref()
            .and_then(|found| found.proposed.as_deref())
            .unwrap_or(self.words.trim())
    }

    /// Finds again after new words or new notes. The active row stays on its object, or goes to
    /// the first good match of the words.
    fn refresh(&mut self, choices: &Choices<V, S>, view: &V) -> bool {
        let source = &choices.source;
        let revision = source.revision(view);
        let typed = self.words.trim();
        let words = typed.to_lowercase();
        let opened = self.found.is_none();
        let start = choices.start.as_ref();
        let mut same_words = false;
        if let Some(found) = &self.found {
            same_words = found.words.to_lowercase() == words;
            if found.words == typed && found.revision == revision {
                return false;
            }
        }
        let matches = source.find(view, &words);
        let named = !words.is_empty();
        let mut creates =
            named && choices.create.is_some() && source.allow_create(view, &matches, &words);
        // A proposal only decides the main Create row. Other ways to create keep their own rules.
        let alternates = if creates { choices.alternates.len() } else { 0 };
        let unusable = named.then(|| source.unusable(view, &matches, typed, creates));
        let mut unusable = unusable.flatten();
        let mut proposed = None;
        if creates
            && unusable.is_none()
            && let Some(propose) = choices.create_as
        {
            match propose(view, typed) {
                Proposal::Create(name) => proposed = Some(name),
                Proposal::Listed => creates = false,
                Proposal::Blocked(why) => unusable = Some(why.into()),
            }
        }
        let command = choices.clear.as_ref().map(|label| label.to_lowercase());
        let clear = command
            .as_ref()
            .is_some_and(|label| label.starts_with(&words));
        let layout = Layout::new(
            clear,
            creates && unusable.is_none(),
            alternates,
            source.count(&matches),
        )
        .second_part(source.second_part(&matches).map(|part| part.0))
        .removal(choices.removal.is_some() && !named);
        let suggests = named || source.suggests(view);
        let suggest = self.list.suggested() || (!same_words && (!opened || start.is_none()));
        let slot = if !suggest {
            let kept = if opened { start } else { self.active.as_ref() };
            kept.and_then(|kept| kept.row(|key| source.position(view, &matches, key)))
        } else if !suggests {
            None
        } else if clear && named {
            // Prefer a matching name to part of a command, even if the match is
            // inside the name (e.g. “no” in “Session 2: North road”).
            let partial = command.as_deref() != Some(words.as_str());
            let row = source
                .starting(view, &matches, &words)
                .or((partial && layout.matches > 0).then_some(0));
            Some(row.map_or(Slot::Clear, Slot::Row))
        } else {
            let best = source.preselect(view, &matches, &words);
            best.map(|at| match at == layout.matches {
                true => Slot::Create,
                false => Slot::Row(at),
            })
        };
        let row = slot.and_then(|slot| layout.row(slot));
        // This list keeps the key itself, in `active`.
        let place = row.map(|row| (row, None));
        self.list.replace_results(place, !same_words);
        if suggest && suggests && source.ranked(&matches) {
            self.list.mark_suggested();
        }
        self.layout = layout;
        self.found = Some(Found {
            revision,
            words: typed.to_owned(),
            matches,
            unusable,
            proposed,
            creation: if choices.popup && layout.create {
                source.create_detail(view, typed)
            } else {
                None
            },
        });
        if suggest || !same_words || row.is_none() {
            self.active = row.and_then(|row| self.identity(row, source, view));
        }
        true
    }

    fn identity(&self, row: usize, source: &S, view: &V) -> Option<Active<S::Key>> {
        self.layout.slot(row)?.row(|&at| {
            let found = self.found.as_ref()?;
            Some(source.rows(view, &found.matches, at..at + 1).pop()?.key)
        })
    }
}

impl<V: 'static, S: PickerSource<V>> RenderOnce for Picker<V, S> {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut choices = self.choices;
        let id = choices.id.clone();
        if self.open_search && self.frame.blocked.is_none() && self.value.is_none() {
            let opener = super::focus::own_handle(&id, window, cx);
            super::focus::jump(&opener, window, cx);
            self.frame.track = Some(opener);
            open(id.clone(), window, cx);
        }
        let open = is_open(&id, window, cx);
        let held = self.frame.blocked.clone().filter(|_| open);
        if self.frame.words.is_some() && choices.clear.is_some() {
            choices.start.get_or_insert(Active::Clear);
        }
        let in_field = matches!(self.value, Some((PickerValue::Field(_), _)));
        let column = match self.value {
            None => self.frame.column(window, cx),
            Some((value, change)) => {
                let id = id.clone();
                let toggle = move |_: &_, window: &mut Window, cx: &mut App| {
                    super::menu::toggle(&id, window, cx);
                };
                let change = change.expanded(open).on_click(toggle);
                match value {
                    PickerValue::Shown(value) => {
                        super::h_flex().min_w_0().child(value).child(change)
                    }
                    PickerValue::Field(field) => v_flex().w_full().child(field.trailing(change)),
                }
            }
        };
        let state = window.use_keyed_state(child(&id, "picker"), cx, |_, _| {
            PickerState::<V, S>::default()
        });
        if !open || held.is_some() {
            if state.read(cx).found.is_some() {
                state.update(cx, |state, _| *state = PickerState::default());
            }
            let Some(reason) = held else {
                return column;
            };
            let reason = super::menu::blocked_reason(reason);
            return open_from(column, &id, true, reason, window, cx);
        }
        let width = self.choices_width.unwrap_or(MIN_WIDTH);
        choices.popup = true;
        let choices = Rc::new(choices);
        let hosted = Hosted { choices, state };
        let first = hosted.state.read(cx).found.is_none();
        if first || in_field {
            hosted.set_words(&self.initial_search, cx);
        }
        let search = (!in_field).then(|| {
            let field = hosted.field(&self.search_name, first, cx);
            div().flex_none().py(XS).child(field)
        });
        let list = hosted.list(window, cx);
        if in_field && first && list.is_some() {
            hosted
                .state
                .update(cx, |state, cx| state.list.focus(window, cx));
        }
        let state = hosted.state.read(cx);
        // The fixed choice is a match too.
        let shown = state.layout.matches + state.layout.lead;
        let empty = shown == 0 && !state.words.trim().is_empty();
        let found = state.found.as_ref();
        let file = match found.and_then(|found| found.creation.as_ref()) {
            Some(Detail::Path(path)) => Some(path),
            _ => None,
        };
        let unusable = found.and_then(|found| found.unusable.clone());
        let line = unusable.or_else(|| {
            empty.then(|| match file {
                Some(_) => found
                    .and_then(|found| hosted.choices.source.no_match_for_create(&found.matches))
                    .unwrap_or("No existing note matches.")
                    .into(),
                None => crate::design::no_matches("choices").into(),
            })
        });
        let line = line.map(super::menu::blocked_reason);
        // A list row has a fixed height. If its path would lose the first folders, let
        // the active destination wrap under the search before Enter writes a file.
        let path = if hosted.choices.form == RowForm::TwoLines
            && matches!(state.active, Some(Active::Create))
            && let Some(path) = file
        {
            Some((
                super::measure::width(window, Type::Small, path) + row_inset(),
                path.clone(),
            ))
        } else {
            None
        };
        let heading = self.search_heading.map(|words| {
            super::text::one_line(Type::Strong, colors().text, words)
                .flex_none()
                .px(S)
                .pt(XS)
        });
        let content = v_flex().children(heading).children(search).children(line);
        // The list gives way inside the frame, so that the search and the ends of the rows stay in view.
        let fit = move |widest: Pixels, tallest| {
            let width = width.min(widest);
            let path = path.filter(|(needed, _)| *needed > width);
            content
                .min_w(width)
                .max_h(tallest)
                .children(path.map(|(_, path)| super::menu::blocked_reason(path)))
                .children(list)
        };
        super::menu::open_fitting(column, &id, true, fit, window, cx)
    }
}

/// A list of choices beside a field of its owner. A picker shows one in its layer.
pub struct Hosted<V: 'static, S: PickerSource<V>> {
    choices: Rc<Choices<V, S>>,
    state: Entity<PickerState<V, S>>,
}

impl<V: 'static, S: PickerSource<V>> Clone for Hosted<V, S> {
    fn clone(&self) -> Self {
        Self {
            choices: Rc::clone(&self.choices),
            state: self.state.clone(),
        }
    }
}

impl<V: 'static, S: PickerSource<V>> Hosted<V, S> {
    /// `true` when the list took the key, from its field or from a row.
    fn on_key(
        &self,
        keystroke: &gpui::Keystroke,
        from_field: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let choices = &*self.choices;
        let (changed, command) = self.state.update(cx, |state, cx| {
            let view = choices.view.read(cx);
            let changed = state.refresh(choices, view);
            let count = state.layout.count();
            let page = state.list.page(choices.row_height(), PAGE);
            let before = state.list.active(count);
            let mut command = state.list.key(keystroke, count, page, from_field);
            // A tie waits for the DM: Enter goes to the first match, and the next Enter takes it.
            if choices.popup
                && before.is_none()
                && ListCommand::from_key(keystroke, from_field) == Some(ListCommand::Open)
                && let Some(first) = state.layout.row(Slot::Row(0))
            {
                state.list.select(first);
                command = Some(ListCommand::First);
            }
            if let Some(heading) = state.layout.heading()
                && state.list.active(count) == Some(heading)
            {
                let up = before.is_some_and(|row| row > heading);
                state
                    .list
                    .select(if up { heading - 1 } else { heading + 1 });
            }
            if command.is_some_and(|key| key != ListCommand::Open)
                && let Some(row) = state.list.active(count)
            {
                state.active = state.identity(row, &choices.source, view);
            }
            (changed, command)
        });
        if command == Some(ListCommand::Open)
            && let Some(active) = self.state.read(cx).active.clone()
        {
            self.choose(active, window, cx);
        } else if changed || command.is_some() {
            choices.view.update(cx, |_, cx| cx.notify());
        }
        if command.is_some() {
            cx.stop_propagation();
        }
        command.is_some()
    }

    fn choose(&self, choice: Active<S::Key>, window: &mut Window, cx: &mut App) {
        let choices = &*self.choices;
        if choices.popup {
            close_open_popup(window, cx);
        }
        self.state.update(cx, |state, _| state.refused = None);
        let words = self.words(cx);
        let answer = choices.view.update(cx, |view, cx| {
            cx.notify();
            let pick = match choice {
                Active::Clear | Active::Removal => Pick::Clear,
                Active::Create => Pick::Create(self.state.read(cx).creation_name().to_owned()),
                Active::Row(key) => Pick::Row(key),
                Active::Alternate(way) => {
                    if let Some(made) = choices.alternates.get(way) {
                        (made.act)(view, words.trim(), window, cx);
                    }
                    return Answer::Took;
                }
            };
            let act = choices.on_pick.as_ref();
            act.map_or(Answer::Took, |act| act(view, pick, &words, window, cx))
        });
        match answer {
            Answer::Deferred => {}
            Answer::Took => self
                .state
                .update(cx, |state, _| *state = PickerState::default()),
            Answer::Refused(why) => {
                self.state.update(cx, |state, _| state.refused = Some(why));
                if choices.popup {
                    super::menu::open_popup(choices.id.clone(), window, cx);
                }
            }
        }
    }

    /// Read the visible range in one batch. The menu can also ask for just the
    /// active choice before it gives the remaining height to the scrolling list.
    fn choices_in<'a>(
        &'a self,
        range: Range<usize>,
        cx: &'a App,
    ) -> impl Iterator<Item = Option<Choice<S::Key>>> + 'a {
        let choices = &*self.choices;
        let (state, view) = (self.state.read(cx), choices.view.read(cx));
        let layout = state.layout;
        let words = state.words.trim();
        let bound = |row| (layout.choice(row).saturating_sub(layout.lead)).min(layout.matches);
        let matched = bound(range.start)..bound(range.end);
        let found = state.found.as_ref().filter(|_| !matched.is_empty());
        let mut found = found
            .map(|found| choices.source.rows(view, &found.matches, matched))
            .unwrap_or_default()
            .into_iter();
        range.map(move |row| {
            let fixed = |key, words, detail| PickerRow { key, words, detail };
            Some(match layout.slot(row)? {
                Slot::Clear => (fixed(Active::Clear, choices.clear.clone()?, None), None),
                Slot::Create => {
                    let words = state.creation_name();
                    let detail = if choices.popup {
                        state.found.as_ref()?.creation.clone()
                    } else {
                        choices.source.create_detail(view, words)
                    };
                    let title = match detail {
                        Some(Detail::Path(_)) => words.rsplit('/').next().unwrap_or(words),
                        _ => words,
                    };
                    let label = format!("{} “{title}”", choices.create.as_ref()?).into();
                    (fixed(Active::Create, label, detail), Some(icons::ADD))
                }
                Slot::Alternate(way) => {
                    let made = choices.alternates.get(way)?;
                    let label = match made.named {
                        true => format!("{} “{words}”", made.label).into(),
                        false => made.label.clone(),
                    };
                    let detail = choices.source.alternate_detail(view, way, words);
                    let row = fixed(Active::Alternate(way), label, detail);
                    (row, Some(icons::ADD))
                }
                Slot::Removal => {
                    let row = fixed(Active::Removal, choices.removal.clone()?, None);
                    (row, Some(icons::REMOVE))
                }
                Slot::Row(_) => {
                    let PickerRow { key, words, detail } = found.next()?;
                    let icon = choices.source.row_icon(view, &key);
                    (fixed(Active::Row(key), words, detail), icon)
                }
            })
        })
    }

    fn menu_hint(&self, width: Pixels, window: &Window, cx: &App) -> Option<SharedString> {
        let state = self.state.read(cx);
        if !window.last_input_was_keyboard()
            || !(state.list.focused(window) || super::field::typing(window))
        {
            return None;
        }
        let at = state.list.active(state.layout.count())?;
        let (row, _) = self.choices_in(at..at + 1, cx).next()??;
        // A file key has its own comparison hint beside the list.
        if matches!(row.detail, Some(Detail::FileKey { .. })) {
            return None;
        }
        let room = width - row_inset();
        let title = row.title();
        let cut = super::measure::width(window, Type::Body, &title) > room;
        let detail = row.detail.as_ref().and_then(|detail| {
            let shown = detail.shown(&row.words)?;
            let measure = |text: &str| super::measure::width(window, Type::Small, text);
            let folder_cut = matches!(detail, Detail::PathThen(path, _)
                if measure(&Detail::folder(path, &row.words)) > room * FOLDER_SHARE);
            (folder_cut || measure(&shown) > room).then_some(shown)
        });
        match (cut, detail) {
            (true, Some(detail)) => Some(format!("{title} · {detail}").into()),
            (true, None) => Some(title.into()),
            (false, detail) => detail,
        }
    }

    fn rows(
        &self,
        range: Range<usize>,
        width: Option<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let choices = &*self.choices;
        let (state, view) = (self.state.read(cx), choices.view.read(cx));
        let layout = state.layout;
        let active = state.list.active(layout.count());
        let whole_list = range == (0..layout.count());
        let made = self.choices_in(range.clone(), cx);
        let part = state
            .found
            .as_ref()
            .and_then(|found| choices.source.second_part(&found.matches));
        let sides = |row: usize| match (layout.slot(row)?, &state.found) {
            (Slot::Row(at), Some(found))
                if matches!(choices.form, RowForm::Wide | RowForm::Stacked) =>
            {
                Some(choices.source.sides(view, &found.matches, at))
            }
            _ => None,
        };
        range
            .zip(made)
            .filter_map(|(row, choice)| {
                if layout.heading() == Some(row) {
                    let words = super::secondary_text(part?.1).truncate();
                    let line = flex_row().h(choices.row_height()).items_center().px(S);
                    return Some(line.child(words).into_any_element());
                }
                let (drawn, icon) = choice?;
                let sides = sides(row).unwrap_or_default();
                let keyed = matches!(drawn.detail, Some(Detail::FileKey { .. }));
                let ordinary = !keyed
                    && width.is_none()
                    && matches!(
                        choices.form,
                        RowForm::Line | RowForm::TwoLines | RowForm::Command
                    );
                let after = if whole_list {
                    let rows = choices.row_height() * (layout.count() - row - 1) as f32;
                    // Title hints on both input paths must also clear the list and popup edges.
                    match choices.form {
                        RowForm::Wide | RowForm::Stacked => {
                            rows + FOCUS_WIDTH + super::menu::frame_inset()
                        }
                        _ => rows,
                    }
                } else {
                    Pixels::ZERO
                };
                let active = (active == Some(row)).then(|| {
                    // Never count rows outside the viewport as space beside the active row.
                    if !whole_list && !keyed && !ordinary {
                        return super::layer::Side::Below;
                    }
                    let clear_above = whole_list
                        && state.list.focused(window)
                        && state.refused.is_none()
                        && state.found.as_ref().is_none_or(|f| f.unusable.is_none());
                    super::layer::Side::List {
                        beside: keyed || ordinary,
                        before: clear_above.then(|| choices.row_height() * row as f32),
                        after,
                    }
                });
                let keyboard = active.is_some() && window.last_input_was_keyboard();
                let hint = if keyed {
                    // The list has already taken space for its focus ring and scroll bar.
                    let size = state.list.scroll().0.borrow().last_item_size;
                    // Leave both keys in view while the DM types. Tab shows the full source.
                    size.map(|size| DetailHint::FileKey {
                        width: size.item.width,
                        focused: keyboard && state.list.focused(window),
                    })
                } else if ordinary {
                    // An inline search (including [[ in a note) keeps the keyboard
                    // while the arrows move through the choices.
                    let focused = keyboard
                        && (state.list.focused(window)
                            || (!choices.popup && super::field::typing(window)));
                    Some(DetailHint::Choice { focused })
                } else if matches!(choices.form, RowForm::Wide | RowForm::Stacked) {
                    Some(DetailHint::Title {
                        after,
                        focused: keyboard,
                    })
                } else {
                    None
                };
                Some(self.row(drawn, sides, icon, active, hint, window))
            })
            .collect()
    }

    fn row(
        &self,
        row: PickerRow<Active<S::Key>>,
        sides: Sides,
        icon: Option<&'static str>,
        active: Option<super::layer::Side>,
        detail_hint: Option<DetailHint>,
        window: &Window,
    ) -> AnyElement {
        let c = colors();
        let mut name = row.title();
        let (choice, words) = (row.key, row.words);
        let id = match &choice {
            Active::Row(key) => format!("row:{key:?}"),
            fixed => format!("{fixed:?}").to_lowercase(),
        };
        let checked = self.choices.start.as_ref() == Some(&choice);
        let below = self.choices.form == RowForm::Stacked;
        let two_lines = below || self.choices.form == RowForm::TwoLines;
        let shown = row.detail.as_ref().and_then(|detail| detail.shown(&words));
        for fact in shown.iter().chain(&sides.facts) {
            name.push_str(&format!(" · {fact}"));
        }
        let choice_hint = matches!(detail_hint, Some(DetailHint::Choice { .. }))
            .then(|| super::tooltip::ChoiceHint::new(name.clone().into(), None));
        let hint_for = |otherwise| match &choice_hint {
            Some(hint) => CutHint::Choice(hint.clone()),
            None => otherwise,
        };
        // In a wide or stacked list the facts stay on the row. Anchor the title to
        // the whole row so neither the pointer nor the keyboard covers its facts.
        let title_hint = match detail_hint {
            Some(DetailHint::Title { after, .. }) => {
                Some(super::tooltip::ChoiceHint::new(words.clone(), Some(after)))
            }
            _ => None,
        };
        let hint = if let Some(hint) = &title_hint {
            CutHint::Choice(hint.clone())
        } else {
            CutHint::Hover
        };
        let title = super::text::hinted_line(Type::Body, c.text, words.clone(), hint_for(hint));
        let suffix = row.detail.as_ref().and_then(|detail| {
            let Detail::Suffix(end, _) = detail else {
                return None;
            };
            let end =
                super::text::hinted_line(Type::Body, c.text, end.clone(), hint_for(CutHint::Hover));
            Some(end.text_ellipsis_start().min_w_0())
        });
        let mut cut_key = false;
        let detail = row.detail.zip(shown).map(|(detail, shown)| {
            let mut key_room = None;
            if let Some(DetailHint::FileKey { width, .. }) = detail_hint {
                let mut room = width - row_padding();
                if sides.group.is_some() {
                    room -= GROUP_WIDTH + S;
                }
                let title = super::measure::width(window, Type::Body, &words);
                let measure = |text: &str| super::measure::width(window, Type::Small, text);
                let facts = sides.facts.iter().fold(Pixels::ZERO, |total, fact| {
                    total + measure(fact) + if below { S } else { S * 2. }
                });
                let title_cut = if two_lines {
                    let cut = title > room;
                    room -= facts;
                    cut
                } else {
                    room -= facts;
                    let limit = room * TITLE_SHARE;
                    room -= title.min(limit) + XS;
                    title > limit
                };
                cut_key = title_cut || measure(&shown) > room;
                key_room = Some(room);
            }
            let text = || {
                super::text::hinted_line(
                    Type::Small,
                    c.muted,
                    shown.clone(),
                    hint_for(CutHint::Hover),
                )
            };
            let line = match detail {
                Detail::Words(_) | Detail::Suffix(..) => text(),
                Detail::Path(_) => text().text_ellipsis_start(),
                Detail::FileKey {
                    file,
                    key,
                    differences,
                } => {
                    let short = key_room.and_then(|room| {
                        short_key(&key, &differences, |s| {
                            super::measure::width(window, Type::Small, s) <= room
                        })
                    });
                    let file = short.is_none().then(|| {
                        super::text::path_line(Type::Small, c.muted, format!("{file} · ")).min_w_0()
                    });
                    let key = short.map(SharedString::from).unwrap_or(key);
                    let key = super::text::one_line(Type::Small, c.muted, key)
                        .text_ellipsis_middle()
                        .flex_none()
                        .max_w_full();
                    flex_row().children(file).child(key)
                }
                Detail::PathThen(path, facts) => {
                    let folder = Detail::folder(&path, &words);
                    let part = |words| {
                        super::text::hinted_line(
                            Type::Small,
                            c.muted,
                            words,
                            hint_for(CutHint::Together(shown.clone())),
                        )
                    };
                    let folder = part(folder).text_ellipsis_start();
                    let facts = part(format!(" · {facts}").into());
                    flex_row()
                        .child(folder.flex_none().max_w(gpui::relative(FOLDER_SHARE)))
                        .child(facts.min_w_0())
                }
            };
            match suffix.is_some() && !two_lines {
                true => line.flex_none().max_w(gpui::relative(0.3)),
                false => line.min_w_0(),
            }
        });
        let extra = active
            .filter(|_| {
                cut_key && matches!(detail_hint, Some(DetailHint::FileKey { focused: true, .. }))
            })
            .map(|side| {
                let key = child(&self.choices.id, "active-detail");
                let hint = super::tooltip::anchored_at(key, name.clone(), "", side);
                div()
                    .absolute()
                    .inset_0()
                    .child(super::layer::room_start(Pixels::ZERO))
                    .child(hint)
                    .child(super::layer::room_end())
            });
        let mark = icon.or(checked.then_some(icons::OK));
        let mark = mark.map(|mark| super::icon(mark, Type::Body, c.text));
        let line = flex_row().items_baseline().gap(XS);
        let anchor = choice_hint.or(title_hint).map(|hint| {
            let keyboard = active
                .filter(|_| {
                    matches!(
                        detail_hint,
                        Some(
                            DetailHint::Choice { focused: true }
                                | DetailHint::Title { focused: true, .. }
                        )
                    )
                })
                .map(|side| (child(&self.choices.id, "active-detail"), side));
            hint.anchor(keyboard)
        });
        let layout = if let Some(suffix) = suffix {
            // The title starts at its least width and grows into the room that is left. So a long
            // title gives way first, and the suffix is cut only when the row has no more room.
            let whole = super::measure::width(window, Type::Body, &words);
            let title = title.flex_basis(whole.min(SUFFIXED_TITLE)).flex_shrink_0();
            let line = line.child(title.flex_grow(1.).max_w(whole)).child(suffix);
            if two_lines {
                v_flex().child(line)
            } else {
                line
            }
        } else if two_lines {
            v_flex().child(title)
        } else {
            let title = title.when(detail.is_some(), |title| {
                title.flex_shrink_0().max_w(gpui::relative(TITLE_SHARE))
            });
            // The details of the commands stand in one column.
            let command = self.choices.form == RowForm::Command;
            let title = title.when(command, |title| title.min_w(COMMAND_WIDTH));
            line.child(title)
        };
        let press = self.clone();
        let item = Row::new(child(&self.choices.id, &id), name.clone())
            .in_picker(active.is_some())
            .height(self.choices.row_height())
            .on_click(move |_, window, cx| {
                press.choose(choice.clone(), window, cx);
            })
            .children(sides.group.map(|group| {
                let group = super::secondary_text(group).whitespace_nowrap();
                group.flex_none().w(GROUP_WIDTH)
            }))
            .child(div().w(ICON_SLOT - S).flex_none().children(mark))
            .children(anchor)
            .children(extra);
        let layout = layout.flex_1().min_w_0();
        let facts = sides.facts.into_iter().map(|fact| {
            let fact = super::secondary_text(fact).whitespace_nowrap();
            fact.flex_none().pl(S)
        });
        let item = if below {
            let detail = div().min_w_0().flex_1().children(detail);
            let line = flex_row().items_baseline().child(detail).children(facts);
            item.child(layout.child(line))
        } else {
            item.child(layout.children(detail)).children(facts)
        };
        let item = if cut_key {
            item.detail(name.clone(), true)
        } else {
            item
        };
        if checked {
            target(item, format!("{name} (checked)")).into_any_element()
        } else {
            item.into_any_element()
        }
    }
}

type MenuChoices<V, S> = Box<dyn FnOnce(&mut App) -> Hosted<V, S>>;

#[derive(IntoElement)]
struct Menu<V: 'static, S: PickerSource<V>> {
    id: ElementId,
    search: &'static str,
    header: AnyElement,
    make: MenuChoices<V, S>,
    room: gpui::Size<Pixels>,
}

/// The search and the list stay in the room of the opener. One open has one set of keys.
pub fn menu<V: 'static, S: PickerSource<V>>(
    id: impl Into<ElementId>,
    trigger: super::Button,
    search: &'static str,
    header: impl IntoElement,
    make: impl FnOnce(&mut App) -> Hosted<V, S> + 'static,
) -> super::MenuButton {
    let id = id.into();
    let key = id.clone();
    let header = header.into_any_element();
    let show = move |width, height| {
        Menu {
            id: key,
            search,
            header,
            make: Box::new(make),
            room: gpui::size(width, height),
        }
        .into_any_element()
    };
    super::MenuButton::fitting(id, trigger, Box::new(show))
}

impl<V: 'static, S: PickerSource<V>> RenderOnce for Menu<V, S> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut opens = false;
        let picker = window.use_keyed_state(child(&self.id, "files"), cx, |_, cx| {
            opens = true;
            (self.make)(cx)
        });
        let picker = picker.read(cx).clone();
        let width = self.room.width.min(crate::gui::theme::LIST_MEASURE);
        let search = div()
            .flex_none()
            .py(XS)
            .w(width)
            .child(picker.field(self.search, opens, cx));
        let list = picker.draw_list(Some(width), window, cx);
        let hint = picker.menu_hint(width, window, cx).map(|words| {
            // Keep the header, search and choices usable even with a long file path.
            let lines = (self.room.height / Type::Small.line_px() / 3.).max(1.) as usize;
            let hint = super::text::lines(Type::Small, colors().text, words, lines);
            v_flex()
                .flex_none()
                .child(super::rule().my(XS))
                .child(hint.px(S).pb(XS))
        });
        v_flex()
            .w(width)
            .max_h(self.room.height)
            .child(self.header)
            .child(search)
            .children(list.map(|list| v_flex().min_h_0().child(super::rule().my(XS)).child(list)))
            .children(hint)
    }
}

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

impl<V: 'static, S: PickerSource<V>> Hosted<V, S> {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        (source, view): (S, Entity<V>),
        create: Option<SharedString>,
        on_pick: impl Fn(&mut V, Pick<S::Key>, &str, &mut Window, &mut Context<V>) -> Answer + 'static,
        cx: &mut App,
    ) -> Self {
        let mut choices = Choices::new(id.into(), name.into(), source, view);
        choices.create = create;
        choices.on_pick = Some(Rc::new(on_pick));
        Self {
            choices: Rc::new(choices),
            state: cx.new(|_| PickerState::default()),
        }
    }

    fn with(mut self, change: impl FnOnce(&mut Choices<V, S>)) -> Self {
        change(Rc::get_mut(&mut self.choices).expect("a new list"));
        self
    }

    pub fn create_alternate(
        self,
        label: impl Into<SharedString>,
        action: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.alternate(Alternate::new((label.into(), false), action))
    }

    /// Another kind of new choice. Its row says the typed name, as the usual one does.
    pub fn create_kind(
        self,
        label: impl Into<SharedString>,
        action: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        self.alternate(Alternate::new((label.into(), true), action))
    }

    fn alternate(self, made: Alternate<V>) -> Self {
        self.with(|choices| choices.alternates.push(made))
    }

    pub fn suggestions(
        id: ElementId,
        (field, input): (Div, SearchEdit),
        width: Pixels,
        make: impl FnOnce(&SearchEdit, &mut App) -> Self,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let Some(layer) = super::layer::suggestions(input.focused(window, cx), width, window, cx)
        else {
            return field;
        };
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
            .list(window, cx)
            .unwrap_or_else(|| super::secondary_text("No matching values.").into_any_element());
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
        layer.attach(field, &child(&id, "choices"), move |layer| {
            layer
                .id(child(&id, "layer"))
                .child(content)
                .child(super::menu::dismiss_outside(move |window, cx| {
                    dismiss(&kept, window, cx)
                }))
        })
    }

    pub fn stacked(self) -> Self {
        self.with(|choices| choices.form = RowForm::TwoLines)
    }

    /// Give the same proposed name to the row and to Create. Show a refusal beside
    /// partial matches. An existing row with that name needs no explanation.
    pub fn create_as(self, propose: CreateAs<V>) -> Self {
        self.with(|choices| choices.create_as = Some(propose))
    }

    pub fn compact(self) -> Self {
        self.with(|choices| choices.form = RowForm::Command)
    }

    pub fn wrap_arrows(self, cx: &mut App) -> Self {
        self.state
            .update(cx, |state, _| state.list.wrap_arrows = true);
        self
    }

    pub fn set_words(&self, words: &str, cx: &mut App) {
        self.state.update(cx, |state, _| {
            if state.words != words {
                state.refused = None;
                words.clone_into(&mut state.words);
            }
        });
    }

    pub fn words(&self, cx: &App) -> String {
        self.state.read(cx).words.clone()
    }

    pub fn field(&self, search_name: &str, focus: bool, cx: &mut App) -> AnyElement {
        self.hosted_field(search_name, focus, true, |_, _| {}, cx)
    }

    pub fn hosted_field(
        &self,
        search_name: &str,
        focus: bool,
        search: bool,
        changed: impl Fn(&str, &mut App) + 'static,
        cx: &mut App,
    ) -> AnyElement {
        let words = self.state.read(cx).words.clone();
        let (field_picker, keys) = (self.clone(), self.clone());
        let field = TextField::new(child(&self.choices.id, "search"), words);
        let field = if search {
            field.search()
        } else {
            field.clearable(child(&self.choices.id, "clear"), "Discard name")
        };
        field
            .placeholder(format!("{search_name}…"))
            .name(search_name.to_owned())
            .focus(focus)
            .on_change(move |words: &str, _, cx| {
                field_picker.set_words(words, cx);
                field_picker.choices.view.update(cx, |_, cx| cx.notify());
                changed(words, cx);
            })
            .list_keys(move |event, window, cx| {
                keys.on_key(&event.keystroke, true, window, cx);
            })
            .into_any_element()
    }

    pub fn key(&self, keystroke: &gpui::Keystroke, window: &mut Window, cx: &mut App) -> bool {
        self.on_key(keystroke, true, window, cx)
    }

    pub fn count(&self, cx: &mut App) -> usize {
        self.state.update(cx, |state, cx| {
            let view = self.choices.view.read(cx);
            state.refresh(&self.choices, view);
            state.layout.count()
        })
    }

    pub fn list(&self, window: &Window, cx: &mut App) -> Option<AnyElement> {
        self.draw_list(None, window, cx)
    }

    /// A menu supplies the available width and bounds the height. Other hosts use one page.
    fn draw_list(
        &self,
        width: Option<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let count = self.count(cx);
        let state = self.state.read(cx);
        let refused = match (&state.refused, &state.found) {
            (None, Some(found)) if self.choices.create_as.is_some() => found.unusable.clone(),
            (why, _) => why.clone(),
        };
        let refused = refused.map(super::menu::blocked_reason);
        if count == 0 {
            return refused;
        }
        let layout = state.layout;
        let (listed, row_height) = (layout.listed(), self.choices.row_height());
        let removal = layout.removal.then(|| {
            let row = self.rows(listed..count, width, window, cx);
            let row = div().px(FOCUS_WIDTH).h(row_height).children(row);
            v_flex()
                .flex_none()
                .when(listed > 0, |part| part.child(super::rule()))
                .child(row)
        });
        let (rows, keys, enter) = (self.clone(), self.clone(), self.state.clone());
        let page = match (self.choices.popup, self.choices.form) {
            _ if width.is_some() => usize::MAX,
            (true, RowForm::Wide | RowForm::Stacked) => usize::MAX,
            (true, _) => PAGE,
            _ => (Density::Read.control() * PAGE as f32 / row_height) as usize,
        };
        let handler = move |event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
            keys.on_key(&event.keystroke, false, window, cx);
        };
        let enter = move |(): &(), window: &mut Window, cx: &mut App| {
            enter.update(cx, |state, cx| state.list.enter(count, window, cx));
        };
        let name = format!("{} choices", self.choices.name).into();
        let list = self.state.update(cx, |state, cx| {
            state.list.draw(
                (child(&self.choices.id, "list"), name),
                row_height,
                (listed, page - usize::from(layout.removal), removal),
                move |range, window, cx| rows.rows(range, width, window, cx),
                (handler, enter),
                cx,
            )
        });
        Some(
            v_flex()
                .min_h_0()
                .children(refused)
                .child(list)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, Slot};

    #[test]
    fn clear_comes_first_and_a_new_name_or_the_removal_last() {
        let layout = |clear, create, alternates| Layout::new(clear, create, alternates, 2);
        let removal = |matches| Layout::new(false, false, 0, matches).removal(true);
        for (layout, expected) in [
            (
                layout(true, true, 2),
                vec![
                    Slot::Clear,
                    Slot::Row(0),
                    Slot::Row(1),
                    Slot::Create,
                    Slot::Alternate(0),
                    Slot::Alternate(1),
                ],
            ),
            (
                layout(false, true, 0),
                vec![Slot::Row(0), Slot::Row(1), Slot::Create],
            ),
            (
                layout(true, false, 1),
                vec![Slot::Clear, Slot::Row(0), Slot::Row(1), Slot::Alternate(0)],
            ),
            (removal(1), vec![Slot::Row(0), Slot::Removal]),
            (removal(0), vec![Slot::Removal]),
        ] {
            assert_eq!(layout.count(), expected.len());
            for (row, slot) in expected.into_iter().enumerate() {
                assert_eq!(
                    (layout.slot(row), layout.row(slot)),
                    (Some(slot), Some(row))
                );
            }
            assert_eq!(layout.slot(layout.count()), None);
        }
    }

    /// The heading is a row with no choice, between two choices.
    #[test]
    fn a_second_part_has_a_heading() {
        let layout = Layout::new(true, true, 0, 3).second_part(Some(1));
        let slots: Vec<_> = (0..layout.count()).map(|row| layout.slot(row)).collect();
        let row = |at| Some(Slot::Row(at));
        let (clear, create) = (Some(Slot::Clear), Some(Slot::Create));
        assert_eq!(slots, [clear, row(0), None, row(1), row(2), create]);
        for (at, slot) in slots.into_iter().enumerate() {
            assert!(slot.is_none_or(|slot| layout.row(slot) == Some(at)));
        }
        let layout = Layout::new(false, false, 0, 2).second_part(Some(1));
        let last = layout.removal(true);
        assert_eq!((last.listed(), last.slot(3)), (3, Some(Slot::Removal)));
        for alone in [0, 3] {
            let layout = Layout::new(false, false, 0, 3).second_part(Some(alone));
            assert_eq!((layout.heading(), layout.count()), (None, 3));
        }
    }
}
