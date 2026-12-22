//! The list of the Library: what it shows, its search, and the links that open an entry.
use super::*;
use crate::lookup::card::Destination;
use crate::matching::CLOSE_NAMES;
use splat::content::creature_filter::{Choices, Facet, Filter, Filtered};

pub type Query = (index::Place, String);

/// What the list is narrowed to. A search has its own filter, and so has the list of all kinds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub scope: Scope,
    pub section: Section,
    pub unreadable_kind: Option<Section>,
    pub filter: Filter,
    pub all_filter: Filter,
    pub search_filter: Filter,
    pub search: String,
}

impl View {
    pub fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    pub fn place(&self) -> index::Place {
        (self.scope, self.section, self.unreadable_kind)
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
}

/// A place in the history: an entry and the list beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub file: FileId,
    pub view: View,
    pub preview: bool,
    pub list: Option<design::list_place::ListPlace>,
}

/// Where the list scrolls to.
#[derive(Clone, Debug, PartialEq)]
pub enum Reveal {
    Row,
    Place(Option<design::list_place::ListPlace>),
}

/// The files that one link can mean.
#[derive(Clone)]
pub struct LinkChoices {
    source: Reading,
    heading: Option<String>,
    pub rows: Vec<(String, Reading)>,
}

pub struct EntryRow {
    pub at: usize,
    pub name: String,
    pub subtitle: String,
    pub hover: String,
    /// The entry that a drag carries.
    pub file: Option<EntryFile>,
}

/// The rows of the list by id. An id is good until the next load.
pub struct Rows {
    found: Arc<index::Found>,
    load: Revision,
}

impl Rows {
    pub fn id(&self, row: usize) -> Option<String> {
        Some(format!("{:?}#{}", self.load, self.found.note(row)?))
    }

    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.found.row_of(self.note_of(id)?)
    }

    /// The note of a row, also when the list does not hold it now.
    pub fn note_of(&self, id: &str) -> Option<usize> {
        let (load, at) = id.split_once('#')?;
        (load == format!("{:?}", self.load)).then(|| at.parse().ok())?
    }
}

impl Library {
    pub fn searching_bodies(&self) -> bool {
        self.body_search.busy()
    }

    pub fn query(&self) -> Query {
        let filter = self.view.filter();
        let words = self.view.search.trim().to_lowercase();
        (self.view.place(), format!("{words}\n{filter:?}"))
    }

    pub fn found(&self) -> Option<&Arc<index::Found>> {
        self.found.as_ref().map(|(_, found)| found)
    }

    pub fn selected_row(&self) -> Option<usize> {
        self.found()?.row_of(self.open?)
    }

    /// Search again when the words, the filter or the notes changed, and keep the open entry only
    /// while the list holds it.
    pub(super) fn find_rows(&mut self) {
        let query = self.query();
        let Some(loaded) = &self.loaded else { return };
        let old = self.found.as_ref();
        let asked = old.is_some_and(|(old, _)| *old == query);
        if old.is_some() && !asked && matches!(self.reveal, Some(Reveal::Place(_))) {
            self.reveal = None;
        }
        let keep = asked && old.is_some_and(|(_, found)| found.of(loaded.index()));
        if !keep || self.body_search.busy() {
            if old.is_none_or(|(old, _)| old.0.0 != query.0.0) && self.reveal.is_none() {
                self.reveal = Some(Reveal::Row);
            }
            let words = self.view.search.trim().to_lowercase();
            let filter = self.view.filter();
            let ctx = self.ctx.as_ref();
            let found = self
                .body_search
                .find(ctx, loaded, query.0, &words, &filter, keep);
            if let Some(found) = found {
                self.found = Some((query, Arc::new(found)));
            }
        }
        let linked = self.opened_by == OpenedBy::Link
            && self.open_note().is_some_and(|note| !note.is_manifest());
        if self.dirty()
            || self.disk.is_some()
            || self.body_search.busy()
            || self.about_open()
            || self.selected_row().is_some()
            || linked
        {
            return;
        }
        let narrowed = self.view.section != Section::All
            || self.view.searching()
            || !self.view.filter().is_empty();
        let first = self
            .found()
            .filter(|found| narrowed && found.typo_from() > 0);
        match first.and_then(|found| found.note(0)) {
            Some(at) => self.show(at, OpenedBy::Preview),
            None => self.close_entry(),
        }
    }

    fn close_entry(&mut self) {
        self.open = None;
        self.source = false;
        self.draft.clear();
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
        let waits = self.body_search.busy() && matches!(self.reveal, Some(Reveal::Place(_)));
        self.reveal.take_if(|_| !waits)
    }

    /// The open entry stays although the list does not hold it.
    pub fn outside(&self) -> Option<&str> {
        let note = self.open_note().filter(|note| !note.is_manifest())?;
        let outside = self.opened_by == OpenedBy::Link && self.selected_row().is_none();
        outside.then(|| note.name())
    }

    pub fn count(&self, section: Section, kind: Option<Section>) -> usize {
        self.loaded.as_ref().map_or(0, |loaded| {
            loaded.index().count(self.view.scope, section, kind)
        })
    }

    pub fn total(&self) -> usize {
        self.count(Section::All, None)
    }

    pub fn empty_scope(&self) -> bool {
        self.loaded.is_some()
            && self.view.scope == Scope::Campaign
            && self.total() == 0
            && !self.dirty()
            && self.disk.is_none()
    }

    pub fn filter_choices(&self) -> Arc<Choices> {
        self.loaded
            .as_ref()
            .map_or_else(Default::default, |loaded| {
                loaded.index().choices(self.view.scope)
            })
    }

    /// The scopes to choose from, and where the group of single sources starts.
    pub fn scope_choices(&self, campaigns: &Campaigns) -> (Vec<(Scope, String)>, usize) {
        let named = |scope| (scope, scope_name(campaigns, scope));
        let campaign = campaigns.active_id().is_some();
        let mut choices = Vec::new();
        choices.extend(campaign.then(|| named(Scope::Uses)));
        choices.push(named(Scope::All));
        let group = choices.len();
        choices.push(named(Scope::Builtin));
        let packages = campaigns.labeled_packages().into_iter();
        choices.extend(packages.map(|(module, label)| (Scope::Package(module.id), label)));
        choices.extend(campaign.then(|| named(Scope::Campaign)));
        (choices, group)
    }

    /// The DM works with the list or the reader: the entry is an ordinary one now.
    fn end_exception(&mut self) {
        if self.opened_by == OpenedBy::Link {
            self.opened_by = OpenedBy::Dm;
        }
    }

    pub fn use_reader(&mut self) {
        if self.opened_by == OpenedBy::Preview {
            self.opened_by = OpenedBy::Dm;
        }
    }

    pub fn choose_scope(&mut self, scope: Scope) {
        if scope != self.view.scope {
            self.end_exception();
            self.view.section = Section::All;
            self.view.unreadable_kind = None;
        }
        self.view.scope = scope;
    }

    pub fn choose_section(&mut self, section: Section, kind: Option<Section>) {
        self.end_exception();
        if self.about_open() && !self.dirty() && self.disk.is_none() {
            self.close_entry();
        }
        self.view.section = section;
        self.view.unreadable_kind = kind;
    }

    pub fn set_search(&mut self, words: &str) {
        self.end_exception();
        if !self.view.searching() && !words.trim().is_empty() {
            self.view.search_filter = self.view.filter();
        }
        words.clone_into(&mut self.view.search);
    }

    pub fn set_filter(&mut self, part: Filter) {
        self.end_exception();
        if self.view.searching() {
            self.view.search_filter = part;
        } else if self.view.section == Section::All {
            self.view.all_filter = part;
        } else if let Some((facts, _)) = self.view.facts() {
            self.view.filter.set_part(facts, part);
        }
    }

    pub fn keep_kind(&mut self, kind: Filtered) {
        self.set_filter(self.view.filter().part(kind.facets()));
        if self.view.section != Section::All && self.view.section.filtered() != Some(kind) {
            self.choose_section(Section::All, None);
        }
    }

    pub fn show_campaign_entries(&mut self) {
        self.view.scope = Scope::Campaign;
        self.view.section = Section::All;
        self.view.search.clear();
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

    pub fn open_about(&mut self) {
        if self.dirty() {
            let why = "Save or discard the open draft to read the package details.";
            return self.acts.refuse(why);
        }
        if let Some(at) = self.about() {
            self.press(at);
            self.view.section = Section::All;
            self.view.unreadable_kind = None;
        }
    }

    /// The words of a list without rows, whether other sources can have a match, and the kinds
    /// whose filters cannot be together.
    pub fn empty_words(&self, campaigns: &Campaigns) -> (String, bool, Vec<Filtered>) {
        let (view, filter) = (&self.view, self.view.filter());
        let kinds = filter.kinds();
        let entries = view
            .facts()
            .map(|(_, entries)| entries)
            .filter(|_| !filter.is_empty());
        let wider = view.scope != Scope::All;
        let (words, wider) = match (&kinds[..], entries) {
            ([kind], _)
                if view.section != Section::All && view.section.filtered() != Some(*kind) =>
            {
                let kind = kind.plural();
                let words = format!(
                    "These filters are for {kind}. Search all kinds or remove the filters."
                );
                return (words, false, kinds);
            }
            ([before @ .., last], Some(_)) if !before.is_empty() => {
                let before: Vec<_> = before.iter().map(|kind| kind.plural()).collect();
                let all = if kinds.len() == 2 {
                    "both"
                } else {
                    "more than one"
                };
                let words = format!(
                    "These filters are for {} and {}, and no entry is {all}. Remove a filter.",
                    before.join(", "),
                    last.plural()
                );
                return (words, false, kinds);
            }
            (_, Some(entries)) if wider => {
                let scope = scope_name(campaigns, view.scope);
                let words = format!(
                    "No {entries} match these filters in {scope}. Remove a filter, or search all sources."
                );
                (words, true)
            }
            (_, Some(entries)) => {
                let words = format!("No {entries} match these filters. Remove a filter.");
                (words, false)
            }
            _ if view.searching() => (design::no_matches("entries"), wider),
            _ if view.scope == Scope::Campaign => ("No campaign entries yet.".into(), false),
            _ => ("No entries in this section.".into(), false),
        };
        (words, wider, Vec::new())
    }

    /// The rows are only names that are close to the words.
    pub fn close_names(&self) -> Option<&'static str> {
        let found = self.found().filter(|_| !self.body_search.busy())?;
        let close = self.view.searching() && !found.is_empty() && found.typo_from() == 0;
        close.then_some(CLOSE_NAMES)
    }

    pub fn entry_row(&self, row: usize, index: Option<&ContentIndex>) -> Option<EntryRow> {
        let (loaded, found) = (self.loaded.as_ref()?, self.found()?);
        let at = found.note(row)?;
        let note = &loaded.notes[at];
        let mut subtitle = loaded.row_line(at, self.view.scope, index);
        if note.error.is_some() && self.open == Some(at) && self.dirty() {
            subtitle = format!("On disk · {subtitle}");
        }
        let mut hover = format!("{}\n{}\n{}", note.name(), subtitle, note.path);
        let marks = [design::icons::WARN, design::icons::ERROR];
        let has_folder = subtitle.ends_with('/');
        if let Some(words) = found.excerpt(at, note) {
            hover.push('\n');
            hover.push_str(words);
            if !has_folder && !marks.iter().any(|mark| subtitle.contains(mark)) {
                let source = match &note.owner {
                    Owner::Builtin => BUILTIN_SHORT,
                    owner => owner.source(),
                };
                let source = subtitle.split(" · ").skip(1).find(|part| *part == source);
                let kind = subtitle.split(" · ").next();
                let parts: Vec<_> = kind.into_iter().chain(source).chain([words]).collect();
                subtitle = parts.join(" · ");
            }
        } else if let Some((label, value)) = found.matched_fact(loaded, at)
            && !has_folder
        {
            let fact = format!(" · {label}: {value}");
            subtitle.push_str(&fact);
            hover.push_str(&fact);
        }
        Some(EntryRow {
            at,
            name: note.name().to_owned(),
            subtitle,
            hover,
            file: entry_file(note),
        })
    }

    pub fn rows(&self) -> Option<Rows> {
        Some(Rows {
            found: Arc::clone(self.found()?),
            load: self.loaded.as_ref()?.load.revision(),
        })
    }

    pub fn note_file(&self, at: usize) -> Option<EntryFile> {
        entry_file(self.note(at)?)
    }

    pub fn deletable(&self, at: usize) -> bool {
        self.note(at)
            .is_some_and(|note| matches!(note.owner, Owner::Campaign(_)) && note.entry.is_some())
    }

    pub fn delete_row(&mut self, at: usize) {
        if self.page_locked().is_none() && self.deletable(at) {
            self.press(at);
            self.delete_entry();
        }
    }

    // Links in the open entry.

    pub fn missing_event(&mut self) {
        self.acts.refuse("This event is no longer on the Timeline.");
    }

    pub fn dismiss_links(&mut self) -> bool {
        self.link_choices.take().is_some()
    }

    /// Offer each file that a link can mean.
    pub fn offer_links(&mut self, target: &str, index: &ContentIndex) {
        use content::links::{Leads, leads_to};
        let (Some(source), Some(loaded)) = (self.reading(), &self.loaded) else {
            return;
        };
        let (Leads::Many(found), link) = leads_to(index, target) else {
            return;
        };
        let mut files = Vec::new();
        for position in found {
            let entry = &index.items[position].entry;
            for &at in loaded.entries_with_id(entry.id) {
                if loaded.notes[at].path == entry.path && !files.contains(&at) {
                    files.push(at);
                }
            }
        }
        let notes: Vec<_> = files.iter().map(|&at| &loaded.notes[at]).collect();
        let id = |note: &&Note| note.entry.as_ref().map(|entry| entry.id);
        if notes.windows(2).all(|pair| id(&pair[0]) == id(&pair[1])) {
            return;
        }
        let named: Vec<_> = notes
            .iter()
            .map(|note| {
                let path = note.owner.root().unwrap_or(Path::new("")).join(&note.path);
                (format!("{} · {}", note.name(), note.owner.label()), path)
            })
            .collect();
        let labels =
            crate::campaigns::folder_labels(named.iter().map(|(n, p)| (n.as_str(), p.as_path())));
        let rows = notes.iter().zip(labels).filter_map(|(note, label)| {
            let (id, file) = (id(note)?, note.file());
            Some((label, Reading { id, file }))
        });
        let heading = link.heading.map(|h| h.rsplit('#').next().unwrap_or(h));
        self.link_choices = Some(LinkChoices {
            heading: heading.map(str::to_owned),
            rows: rows.collect(),
            source,
        });
    }

    /// Open one of the offered files. The answer is the entry and the heading to go to.
    pub fn choose_link(&mut self, target: &Reading) -> Option<(Uuid, Option<String>)> {
        let choices = self.link_choices.take()?;
        let at = self.file_at(target.file.0, &target.file.1)?;
        let note = self.note(at)?;
        let same = note
            .entry
            .as_ref()
            .is_some_and(|entry| entry.id == target.id);
        (same && self.reading().as_ref() == Some(&choices.source) && self.open_link(at))
            .then_some((target.id, choices.heading))
    }

    pub fn note_destination(&self, target: &str, index: &ContentIndex) -> Destination {
        let entry = self.open_note().and_then(|note| note.entry.as_ref());
        let from = entry.map(crate::lookup::NoteFile::of);
        let to = index.note_link(target, from.as_ref());
        if let Destination::Object { id, path, heading } = &to
            && !self.in_open_file(&to)
            && let Some(loaded) = &self.loaded
            && let files = loaded.files_of(*id, path)
            && files > 1
        {
            return Destination::Several {
                heading: heading.clone(),
                files: vec![crate::lookup::NoteFile::new(*id, path); files],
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
        self.open_entry(at);
        true
    }
}
