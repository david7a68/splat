//! The list of the Library: what it shows, its search, and the links that open an entry.
use super::facts::Fact;
use super::*;
use crate::lookup::{NoteFile, card::Destination};
use crate::matching::CLOSE_NAMES;
use splat::content::creature_filter::{Choices, Facet, Filter};

/// What the list shows, and its order.
pub type Query = ((index::Place, String), Sort);

/// What the list is narrowed to. A search has its own filter, and so has the list of all kinds.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct View {
    pub scope: Scope,
    pub section: Section,
    #[serde(skip)]
    pub filter: Filter,
    #[serde(skip)]
    pub all_filter: Filter,
    #[serde(skip)]
    pub search_filter: Filter,
    #[serde(skip)]
    pub search: String,
}

impl View {
    /// The words that the search asks for. A space or a capital letter asks nothing new.
    fn words(&self) -> String {
        self.search.trim().to_lowercase()
    }

    pub fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    pub fn place(&self) -> index::Place {
        (self.scope, self.section)
    }

    /// The facts that the filter offers, and the entries that have them.
    pub fn facts(&self) -> Option<(&'static [Facet], &'static str)> {
        if self.section == Section::All || self.searching() {
            return Some((&Facet::ALL, "entries"));
        }
        let kind = self.section.filtered()?;
        Some((kind.facets(), kind.plural()))
    }

    pub fn filter(&self) -> Filter {
        match self.facts() {
            _ if self.searching() => self.search_filter.clone(),
            _ if self.section == Section::All => self.all_filter.clone(),
            Some((facts, _)) => self.filter.part(facts),
            None => Filter::default(),
        }
    }

    pub(super) fn set_filter(&mut self, part: Filter) {
        if self.searching() {
            self.search_filter = part;
        } else if self.section == Section::All {
            self.all_filter = part;
        } else if let Some((facts, _)) = self.facts() {
            self.filter.set_part(facts, part);
        }
    }

    /// The facts that the rows show and that sort them.
    pub fn columns(&self) -> &'static [Fact] {
        let kind = self.section.filtered().filter(|_| !self.searching());
        kind.map_or(&[], Fact::of)
    }
}

/// A place in the history: an entry and the list beside it. A restart keeps the fields of `kept`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub file: FileId,
    /// An explicit jump can leave and enter the same file.
    #[serde(skip)]
    pub passage: Visit,
    /// The entry in the file, if it could be read.
    pub id: Option<Uuid>,
    pub view: View,
    #[serde(skip)]
    pub sort: Sort,
    pub preview: bool,
    #[serde(skip)]
    pub list: Option<design::list_place::ListPlace>,
    /// The group `Recent` of the list.
    #[serde(skip)]
    pub recent: Arc<[FileId]>,
}

impl Place {
    /// The entry, the scope and the section, for the next time that the campaign opens.
    pub fn kept(&self) -> Self {
        let (scope, section) = (self.view.scope, self.view.section);
        Self {
            file: self.file.clone(),
            passage: Visit::default(),
            id: self.id,
            view: View {
                scope,
                section,
                ..View::default()
            },
            sort: Sort::default(),
            preview: self.preview,
            list: None,
            recent: Arc::default(),
        }
    }
}

/// Where the list scrolls to.
#[derive(Clone, Debug, PartialEq)]
pub enum Reveal {
    /// The first row, which is the active one of a new order.
    Start,
    /// The top. The open entry is the active row.
    Top,
    Row,
    Place(Option<design::list_place::ListPlace>),
}

/// What the DM sees while Enter waits for the rows of a search.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    query: Query,
    form: Form,
    open: Option<(PathBuf, OpenedBy)>,
    /// The row that goes to Lookup next, beside a draft.
    peeks: bool,
    rest: SeenAround,
}

/// The part of it that the Library does not know.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeenAround {
    pub on_page: bool,
    pub campaign: Option<Uuid>,
    pub in_lookup: Option<Uuid>,
}

/// The files that one link can mean.
#[derive(Clone)]
pub struct LinkChoices {
    source: Reading,
    generation: u64,
    words: String,
    files: Vec<NoteFile>,
    heading: Option<String>,
    /// Copies can only be inspected by file. Lookup cannot resolve their shared ID.
    pub copies: bool,
    pub rows: Vec<(String, Reading)>,
}

/// Lookup may sort the same matches on a full read. Compare every copy,
/// including repeated paths and IDs, without moving the rows on screen.
fn by_file(mut files: Vec<NoteFile>) -> Vec<NoteFile> {
    files.sort_unstable_by(|a, b| (a.id(), a.path()).cmp(&(b.id(), b.path())));
    files
}

pub struct EntryRow {
    pub at: usize,
    pub name: String,
    pub line: RowLine,
    /// Which bytes of the line of facts matched the search, before its source.
    pub excerpt: Option<std::ops::Range<usize>>,
    /// The value of each column.
    pub cells: Vec<Option<String>>,
    pub hover: String,
    /// The entry that a drag carries.
    pub file: Option<EntryFile>,
}

/// The rows of the list by the file of each entry, so a row has the same key after a load.
pub struct Rows {
    found: Arc<index::Found>,
    files: index::Files,
}

impl Rows {
    pub fn id(&self, row: usize) -> Option<Arc<str>> {
        self.note_id(self.found.note(row)?)
    }

    pub fn note_id(&self, at: usize) -> Option<Arc<str>> {
        self.files.key(at)
    }

    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.found.row_of(self.note_of(id)?)
    }

    /// The note of a row, also when the list does not hold it now.
    pub fn note_of(&self, id: &str) -> Option<usize> {
        self.files.note(id)
    }
}

impl Library {
    pub fn searching_bodies(&self) -> bool {
        self.search.busy()
    }

    /// The rows that show can be those of the words before.
    pub(super) fn rows_wait(&self) -> bool {
        let shown = self.found.as_ref().map(|(asked, _)| asked);
        self.view.searching() && (self.search.busy() || shown != Some(&self.query()))
    }

    fn seen(&self, rest: SeenAround) -> Seen {
        Seen {
            query: self.query(),
            form: self.form,
            open: self.open_file().map(|file| (file, self.opened_by)),
            peeks: self.peek.is_some(),
            rest,
        }
    }

    /// Enter before the DM chose a row asks for the best match of the words as typed. While their
    /// rows are not there, it waits for them.
    pub fn keep_enter(&mut self, rest: SeenAround) -> bool {
        let waits = self.rows_wait();
        self.enter = waits.then(|| self.seen(rest));
        waits
    }

    /// The rows that Enter was waiting for have arrived.
    pub fn enter_ready(&self) -> bool {
        self.enter.is_some() && !self.rows_wait()
    }

    /// The best match, when the rows come that the Enter waits for: the caller presses it. The wait
    /// ends when the DM sees anything else than at the press.
    pub fn follow_enter(&mut self, rest: SeenAround) -> Option<usize> {
        let same = *self.enter.as_ref()? == self.seen(rest);
        if same && self.rows_wait() {
            return None;
        }
        self.enter = None;
        let row = self.leading_row().unwrap_or(0);
        self.found()?.note(row).filter(|_| same)
    }

    /// The rows came, and Enter opened the one it is for.
    pub fn take_entered(&mut self) -> bool {
        std::mem::take(&mut self.entered)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_search(&mut self, held: bool) {
        self.search.held = held;
    }

    pub fn query(&self) -> Query {
        let (words, filter) = (self.view.words(), self.view.filter());
        let shown = (self.view.place(), format!("{words}\n{filter:?}"));
        (shown, self.sort())
    }

    pub(super) fn kind_sort(&self) -> Sort {
        let sort = self.sorts.get(&self.view.section);
        sort.copied().unwrap_or_default()
    }

    /// The order of the list. A search has its own.
    pub fn sort(&self) -> Sort {
        match self.view.columns() {
            [] => Sort::default(),
            _ => self.kind_sort(),
        }
    }

    pub fn found(&self) -> Option<&Arc<index::Found>> {
        self.found.as_ref().map(|(_, found)| found)
    }

    pub fn selected_row(&self) -> Option<usize> {
        self.found()?.row_of(self.open?)
    }

    /// Search again when the words, the filter or the notes changed. Only the DM's own change opens
    /// another best match. An entry that the DM opened stays while the list holds it.
    pub(super) fn find_rows(&mut self, pending: Option<&str>) {
        let query = self.query();
        let Some(loaded) = &self.loaded else { return };
        let old = self.found.as_ref();
        let asked = old.is_some_and(|(old, _)| *old == query);
        if old.is_some() && !asked && matches!(self.reveal, Some(Reveal::Place(_))) {
            self.reveal = None;
        }
        let (words, filter) = (self.view.words(), self.view.filter());
        let plain = self.view.section == Section::All && words.is_empty() && filter.is_empty();
        let index = loaded.index();
        let current = old.is_some_and(|(_, found)| found.of(index));
        // The rows of the same search stay until its answer after a change of the files. An open
        // entry that they do not show comes first with the names.
        let keep = current || asked && (self.open.is_none() || self.selected_row().is_some());
        // A load ends the rows, but the DM still looks at the same list.
        let same_list = self.recent_shown.0.as_ref() == Some(&query);
        // The rows stay in their places while the DM opens them.
        if !same_list {
            self.recent_shown = (Some(query.clone()), self.recent.as_slice().into());
        }
        if !(asked && current) || self.search.busy() {
            let ((place, _), sort) = &query;
            let other = old.map_or(!same_list, |(((old, _), _), _)| old.0 != place.0);
            // The DM did not choose a preview, so the groups show from the first.
            let preview = self.open.is_some() && self.opened_by == OpenedBy::Preview;
            let top = plain && preview && old.is_some() && !asked;
            let ctx = self.ctx.as_ref();
            let found = self.search.find(ctx, index, *place, &words, &filter, keep);
            if let Some(found) = found {
                if (other || top) && self.reveal.is_none() {
                    self.reveal = Some(if top { Reveal::Top } else { Reveal::Row });
                }
                let recent = self.recent_shown.1.iter();
                let recent = recent.filter_map(|(owner, path)| loaded.file(*owner, path));
                let found = match plain {
                    true => index.grouped(place.0, recent),
                    false => index.sorted(loaded, found, *sort),
                };
                self.found = Some((query, Arc::new(found)));
            }
        }
        let waiting = self.enter.is_some() || self.search.busy();
        let linked = self.opened_by == OpenedBy::Link
            && self.open_note().is_some_and(|note| !note.is_manifest());
        let about_stays = self.about_open() && !self.best_opens;
        if waiting || self.draft_holds() || about_stays || linked {
            return;
        }
        // A late answer can move the row. Only a missing choice gives way to the best match.
        if pending.and_then(|id| self.rows()?.row_of(id)).is_some() {
            return;
        }
        let first = || self.found().and_then(|found| found.first());
        let row = self.leading_row().or_else(|| first().filter(|_| !plain));
        let note = row.and_then(|row| self.found()?.note(row));
        let note = note.filter(|&at| self.open == Some(at) || self.previews(at));
        self.best_opens = false;
        match note {
            Some(at) if self.open == Some(at) => {}
            Some(at) => self.show(at, OpenedBy::Preview),
            None => self.close_entry(),
        }
    }

    /// The row that the reader shows, that Enter opens and that Down goes on from: the best match
    /// for new words, beside a draft or with no open entry, else the open entry.
    pub fn leading_row(&self) -> Option<usize> {
        let best = self.best_opens || self.draft_holds() || self.open.is_none();
        if self.view.searching() && best {
            self.found()?.first()
        } else {
            self.selected_row()
        }
    }

    /// The list can open the entry by itself. One that takes the DM to another page or into a draft
    /// opens on Enter only.
    pub(super) fn previews(&self, at: usize) -> bool {
        let note = self.note(at);
        note.is_some_and(|note| !note.has_own_page() && !self.has_draft(&note.file()))
    }

    /// The name of the entry that Enter opens, when it opens on Enter only. `active`: the row that the
    /// DM moved to, else the best match.
    pub fn waits_for_enter(&self, active: Option<usize>) -> Option<&str> {
        let row = active.or_else(|| self.leading_row())?;
        let at = self.found()?.note(row)?;
        self.note(at).filter(|_| !self.previews(at)).map(Note::name)
    }

    fn draft_holds(&self) -> bool {
        self.dirty() || self.disk.is_some()
    }

    pub(super) fn close_entry(&mut self) {
        self.open = None;
        self.source = false;
        self.start_draft("");
    }

    /// The DM scrolled: the list does not go back to the place of the history.
    pub fn set_list_place(&mut self, place: Option<design::list_place::ListPlace>) {
        if self.list_place != place {
            if self.list_place.is_some() && matches!(self.reveal, Some(Reveal::Place(_))) {
                self.reveal = None;
            }
            self.list_place = place;
        }
    }

    pub fn take_reveal(&mut self) -> Option<Reveal> {
        let waits = self.search.busy() && matches!(self.reveal, Some(Reveal::Place(_)));
        self.reveal.take_if(|_| !waits)
    }

    /// The open entry stays although the list does not hold it.
    pub fn outside(&self) -> Option<&str> {
        let note = self.open_note().filter(|note| !note.is_manifest())?;
        let outside = self.opened_by == OpenedBy::Link && self.selected_row().is_none();
        outside.then(|| note.name())
    }

    pub fn outside_label(&self) -> Option<String> {
        self.outside()?;
        Some(self.loaded.as_ref()?.name_with_source(self.open?))
    }

    pub fn count(&self, section: Section) -> usize {
        let scope = self.view.scope;
        self.loaded
            .as_ref()
            .map_or(0, |loaded| loaded.index().count(scope, section))
    }

    pub fn total(&self) -> usize {
        self.count(Section::All)
    }

    pub fn filter_choices(&self) -> Arc<Choices> {
        self.loaded
            .as_ref()
            .map_or_else(Default::default, |loaded| {
                loaded.index().choices(self.view.scope)
            })
    }

    /// The scopes to choose from, each with its count, and where the group of packages starts.
    pub fn scope_choices(
        &self,
        campaigns: &Campaigns,
    ) -> (Vec<(Scope, String, Option<usize>)>, usize) {
        let campaign = campaigns.active_id().is_some();
        let own = [Scope::Uses, Scope::Campaign].into_iter();
        let mut choices: Vec<_> = own.filter(|_| campaign).chain([Scope::All]).collect();
        let group = choices.len();
        choices.push(Scope::Builtin);
        let named = |scope| (scope, scope_name(campaigns, scope));
        let packages = campaigns.labeled_packages();
        let packages = packages.map(|(module, label)| (Scope::Package(module.id), label));
        let index = self.loaded.as_ref().map(|loaded| loaded.index());
        let counted = |(scope, label)| {
            let count = index.map(|index| index.count(scope, Section::All));
            (scope, label, count)
        };
        let choices = choices.into_iter().map(named).chain(packages);
        (choices.map(counted).collect(), group)
    }

    /// The DM asks for other rows. An entry that a link opened is an ordinary one now, and one that
    /// the list opened gives way to the new best match. An entry that waits for a load stays closed.
    fn ask(&mut self) {
        self.wanted = None;
        match self.opened_by {
            OpenedBy::Link => self.opened_by = OpenedBy::Dm,
            OpenedBy::Preview => self.open_best(),
            OpenedBy::Dm => {}
        }
    }

    fn open_best(&mut self) {
        self.best_opens = self.view.searching() && !self.draft_holds();
    }

    /// True when the DM starts reading the entry that the list opened.
    pub fn use_reader(&mut self) -> bool {
        if self.opened_by != OpenedBy::Preview {
            return false;
        }
        self.opened_by = OpenedBy::Dm;
        self.count_recent();
        true
    }

    pub fn choose_scope(&mut self, scope: Scope) {
        if scope != self.view.scope {
            self.ask();
            self.view.section = Section::All;
        }
        self.view.scope = scope;
    }

    pub fn choose_section(&mut self, section: Section) {
        self.ask();
        if self.about_open() && !self.dirty() && self.disk.is_none() {
            self.close_entry();
        }
        self.view.section = section;
    }

    pub fn set_search(&mut self, words: &str) {
        let (asked, filter) = (self.view.words(), self.view.filter());
        words.clone_into(&mut self.view.search);
        if self.view.words() == asked {
            return;
        }
        if asked.is_empty() {
            self.view.search_filter = filter;
        }
        self.ask();
        self.open_best();
    }

    pub fn set_filter(&mut self, part: Filter) {
        self.ask();
        self.view.set_filter(part);
    }

    /// An entry that the list opened gives way to the first one of the new order.
    pub fn sort_by(&mut self, by: Option<Fact>) {
        if self.opened_by == OpenedBy::Preview && !self.draft_holds() {
            self.close_entry();
        }
        let sort = self.kind_sort().press(by);
        self.sorts.insert(self.view.section, sort);
        self.reveal = Some(Reveal::Start);
    }

    pub fn show_campaign_entries(&mut self) {
        // An editor beside Lookup can occupy the whole page. Leave it as we do for a row press.
        if self.disk.is_some() || !self.leave_draft() {
            self.acts.refuse(CHANGED_FILE_FIRST);
            return;
        }
        self.form = Form::Closed;
        if self.open.is_some() {
            self.close_entry();
        }
        self.view.scope = Scope::Campaign;
        self.view.section = Section::All;
        self.view.search.clear();
        self.view.all_filter = Filter::default();
        self.ask();
    }

    /// Open a file from the menu of the files to fix.
    pub fn open_broken(&mut self, (owner, path): &FileId) {
        let at = self
            .file_at(*owner, path)
            .filter(|_| self.page_locked().is_none());
        let Some(at) = at else { return };
        if let (OwnerKey::Package(id), Some(true)) = (owner, self.note(at).map(Note::is_manifest)) {
            self.view.scope = Scope::Package(*id);
        }
        self.open_entry(at);
    }

    /// The manifest of the package that the list shows.
    pub fn about(&self) -> Option<usize> {
        match self.view.scope {
            Scope::Package(package) => self.loaded.as_ref()?.index().about(package),
            _ => None,
        }
    }

    pub fn about_open(&self) -> bool {
        self.open_note().is_some_and(|note| {
            let shown = matches!(self.view.scope, Scope::Package(id) if note.owner.package_id() == Some(id));
            note.is_manifest() && shown
        })
    }

    /// False when a draft whose file changed holds the page.
    pub fn open_about(&mut self) -> bool {
        let Some(at) = self.about() else { return false };
        if self.open != Some(at) && !self.leave_draft_or_refuse() {
            return false;
        }
        self.view.section = Section::All;
        self.press(at)
    }

    fn hidden(&self) -> Option<(index::HiddenBy, usize)> {
        self.found()?.hidden.filter(|_| !self.search.busy())
    }

    /// How many matches the kind, or else the sources, of the list leave out.
    pub fn hidden_words(&self) -> Option<String> {
        let (by, count) = self.hidden()?;
        let count = match self.found()?.is_empty() {
            true => design::count(count, "match", "matches"),
            false => design::count(count, "more", "more"),
        };
        Some(match by {
            index::HiddenBy::Kind => format!("{count} in other kinds"),
            index::HiddenBy::Sources => format!("{count} in other sources"),
        })
    }

    /// The words and the filter stay, and so do the sources when the kind hid the matches.
    pub fn show_hidden(&mut self) {
        if let Some((index::HiddenBy::Sources, _)) = self.hidden() {
            self.choose_scope(Scope::All);
        }
        self.choose_section(Section::All);
    }

    /// Why no row shows.
    pub fn empty_words(&self, campaigns: &Campaigns) -> String {
        let (view, scope) = (&self.view, self.view.scope);
        match view.facts().filter(|_| !view.filter().is_empty()) {
            Some((_, entries)) => {
                let place = match scope {
                    Scope::All => String::new(),
                    _ => format!(" in {}", scope_words(campaigns, scope)),
                };
                let words = match view.searching() {
                    true => format!("“{}” and ", view.search.trim()),
                    false => String::new(),
                };
                format!("No {entries} match {words}these filters{place}. Remove a filter.")
            }
            None if view.searching() => {
                let things = match self.hidden() {
                    Some((index::HiddenBy::Kind, _)) => {
                        format!("entries in {}", view.section.label())
                    }
                    Some(_) => format!("entries in {}", scope_words(campaigns, scope)),
                    None => "entries".to_owned(),
                };
                design::none_match(&things, &view.search)
            }
            None => "No entries in this section.".into(),
        }
    }

    /// The rows are only names that are close to the words.
    pub fn close_names(&self) -> Option<&'static str> {
        let found = self.found().filter(|_| !self.search.busy())?;
        let close = self.view.searching() && !found.is_empty() && found.typo_from() == 0;
        close.then_some(CLOSE_NAMES)
    }

    pub fn entry_row(
        &self,
        row: usize,
        index: Option<&ContentIndex>,
        columns: &[Fact],
    ) -> Option<EntryRow> {
        self.entry_row_with_armor(row, index, columns, |_| None)
    }

    pub fn entry_row_with_armor(
        &self,
        row: usize,
        index: Option<&ContentIndex>,
        columns: &[Fact],
        armor: impl FnOnce(&Note) -> Option<String>,
    ) -> Option<EntryRow> {
        let (loaded, found) = (self.loaded.as_ref()?, self.found()?);
        let at = found.note(row)?;
        let note = &loaded.notes[at];
        let place = found.group(row).unwrap_or(self.view.place());
        let armor = armor(note);
        let mut line =
            loaded.row_line_with_armor(at, (place, self.sort().by), index, armor.as_deref());
        if note.error.is_some() && self.open == Some(at) && self.dirty() {
            line.parts.insert(0, "On disk".to_owned());
        }
        let mut hover = format!("{}\n{}\n{}", note.name(), line.whole(), note.path);
        // A fault keeps its explanation. A folder has its own place after the excerpt.
        let fault = line.mark.is_some() || note.entry.is_none();
        // Keep the full facts in the hint. In the row, replace the less important
        // facts with the match, and tell the renderer exactly which bytes to keep.
        let mut excerpt = None;
        if let Some((words, hit)) = found.excerpt(at, note) {
            hover = format!("{hover}\n{words}");
            if !fault {
                line.parts.truncate(1);
                excerpt = Some(line.push_match(words, hit));
                if !line.shared && line.folder.is_none() && !note.has_own_page() {
                    line.source.clear();
                }
            }
        } else if let Some((label, value, hit)) = found.matched_fact(loaded, at) {
            let words = format!("{label}: {value}");
            let shown = line.facts().find(&value);
            if shown.is_none() {
                hover = format!("{hover}\n{words}");
            }
            if !fault {
                excerpt = Some(if let Some(start) = shown {
                    start + hit.start..start + hit.end
                } else {
                    line.parts
                        .truncate(1 + usize::from(self.view.section == Section::All));
                    let start = words.len() - value.len();
                    line.push_match(words, start + hit.start..start + hit.end)
                });
            }
        }
        Some(EntryRow {
            at,
            name: note.name().to_owned(),
            line,
            excerpt,
            cells: loaded.index().cells(loaded, at, columns),
            hover,
            file: entry_file(note),
        })
    }

    pub fn rows(&self) -> Option<Rows> {
        Some(Rows {
            found: Arc::clone(self.found()?),
            files: self.loaded.as_ref()?.index().files(),
        })
    }

    pub fn note_file(&self, at: usize) -> Option<EntryFile> {
        entry_file(self.note(at)?)
    }

    pub fn missing_event(&mut self) {
        self.acts.refuse("This event is no longer on the Timeline.");
    }

    pub fn dismiss_links(&mut self) -> bool {
        self.link_choices.take().is_some()
    }

    /// Offer each file that a link can mean.
    pub fn offer_links(
        &mut self,
        files: Vec<NoteFile>,
        words: String,
        heading: Option<String>,
        generation: u64,
    ) {
        let (Some(source), Some(loaded)) = (self.reading(), &self.loaded) else {
            return;
        };
        // A copy can share an ID or even a path. Visit each ID once and
        // keep Lookup's order, with all the Library owners of each file.
        let mut wanted = HashMap::<Uuid, HashMap<&str, usize>>::new();
        for (row, file) in files.iter().enumerate() {
            let paths = wanted.entry(file.id()).or_default();
            paths.entry(file.path()).or_insert(row);
        }
        let mut found = vec![Vec::new(); files.len()];
        for (id, paths) in wanted {
            for &at in loaded.entries_with_id(id) {
                let note = &loaded.notes[at];
                if let Some(&row) = paths.get(note.path.as_str()) {
                    found[row].push(note);
                }
            }
        }
        let notes: Vec<_> = found.into_iter().flatten().collect();
        if notes.len() < 2 {
            return;
        }
        let id = |note: &&Note| note.entry.as_ref().map(|entry| entry.id);
        let copies = notes.iter().all(|note| id(note) == id(&notes[0]));
        let named: Vec<_> = notes
            .iter()
            .map(|note| {
                let root = note.owner.root().unwrap_or(Path::new(""));
                let owner = note.owner.label();
                if copies {
                    (format!("Inspect {owner} · {}", note.path), root.to_owned())
                } else {
                    (format!("{} · {owner}", note.name()), root.join(&note.path))
                }
            })
            .collect();
        let labels =
            crate::campaigns::folder_labels(named.iter().map(|(n, p)| (n.as_str(), p.as_path())));
        let rows = notes.iter().zip(labels).filter_map(|(note, label)| {
            let (id, file) = (id(note)?, note.file());
            Some((label, Reading { id, file }))
        });
        self.link_choices = Some(LinkChoices {
            generation,
            words,
            files: by_file(files),
            heading,
            copies,
            rows: rows.collect(),
            source,
        });
    }

    /// Lookup can finish after Library and confirm the same catalogue while
    /// adding a match to a link the DM has already pressed.
    pub(super) fn check_link_choices(&mut self, ctx: &StateContext) {
        let Some(mut choices) = self.link_choices.take() else {
            return;
        };
        let Some(index) = ctx.get(splat_content_ui::requests::LINK_INDEX) else {
            return;
        };
        if self.reading().as_ref() != Some(&choices.source) {
            return;
        }
        if choices.generation != index.generation() {
            let Destination::Several { files, heading, .. } =
                self.note_destination(&choices.words, &index)
            else {
                return;
            };
            if by_file(files) != choices.files || heading != choices.heading {
                return;
            }
            choices.generation = index.generation();
        }
        self.link_choices = Some(choices);
    }

    /// Open one of the offered files. The answer is the entry and the heading to go to.
    pub fn choose_link(&mut self, target: &Reading) -> Option<(Uuid, Option<String>)> {
        let choices = self
            .link_choices
            .take_if(|c| c.rows.iter().any(|(_, file)| file == target))?;
        let at = self.file_at(target.file.0, &target.file.1)?;
        let note = self.note(at)?;
        let same = note
            .entry
            .as_ref()
            .is_some_and(|entry| entry.id == target.id);
        if !same || self.reading().as_ref() != Some(&choices.source) {
            return None;
        }
        if choices.copies {
            // Inspection needs this exact file and its repair controls in Library.
            if self.leave_draft_or_refuse() {
                self.open_beside_search(at);
            }
            return None;
        }
        self.open_link(at).then_some((target.id, choices.heading))
    }

    pub fn note_destination(&self, target: &str, index: &ContentIndex) -> Destination {
        let entry = self.open_note().and_then(|note| note.entry.as_ref());
        let from = entry.map(NoteFile::of);
        let to = index.note_link(target, from.as_ref());
        if let Destination::Object { id, path, heading } = &to
            && !self.in_open_file(&to)
            && let Some(loaded) = &self.loaded
            && let files = loaded.files_of(*id, path)
            && files > 1
        {
            return Destination::Several {
                heading: heading.clone(),
                files: vec![NoteFile::new(*id, path); files],
                words: target.to_owned(),
            };
        }
        to
    }

    pub fn in_open_file(&self, to: &Destination) -> bool {
        let open = self.open_note().and_then(|note| note.entry.as_ref());
        matches!((to, open), (Destination::Object { id, path, .. }, Some(entry))
            if *id == entry.id && *path == entry.path)
    }

    /// Open the one file that a link names. The answer is false when more than one fits.
    pub fn open_link_to(&mut self, id: Uuid, path: &str, owner: Option<&str>) -> bool {
        let Some(loaded) = &self.loaded else {
            return false;
        };
        let files = loaded.entries_with_id(id);
        let named: Vec<_> = files
            .iter()
            .copied()
            .filter(|&at| {
                let note = &loaded.notes[at];
                note.path == path
                    && owner.is_none_or(|owner| format!("{:?}", note.owner.key()) == owner)
            })
            .collect();
        match named[..] {
            [at] => self.open_link(at),
            [] if files.is_empty() => {
                self.peek = Some(Peek::Link(id));
                true
            }
            _ => false,
        }
    }

    pub fn open_link(&mut self, at: usize) -> bool {
        self.dismiss_links();
        if self.dirty() {
            self.peek_at(at);
            return self.peek.is_some();
        }
        self.open_beside_search(at);
        true
    }
}
