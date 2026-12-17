//! The Library page as data and acts, for the GPUI page that draws it
//! (`gui::pages::library`): the header, the list's work (after `Library::begin`), the reader
//! pane's data and its footer's typed lines (`design::outcome::plain`), and the forms.
pub use super::presentation::Section;
use super::*;
use crate::design::outcome::Fault as _;
pub use crate::design::outcome::plain::PlainLine as FooterLine;
pub use crate::matching::CLOSE_NAMES;
use crate::state_context::StateContext;
use splat::content::creature_filter::{Facet, Filtered};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// The list's logic, shared by both UIs.

/// An entry row's second line: its kind line without the scope's own owner, led by its table
/// faults or its broken links when it has any.
pub fn row_subtitle(
    loaded: &Loaded,
    note: &Note,
    line: &str,
    scope: Scope,
    index: Option<&crate::lookup::ContentIndex>,
) -> String {
    let subtitle = match (&note.owner, scope) {
        (Owner::Campaign(_), Scope::Campaign) => line.strip_suffix(" · Campaign").unwrap_or(line),
        (Owner::Package(module), Scope::Package(id)) if module.id == id => line
            .strip_suffix(&format!(" · {}", module.name))
            .unwrap_or(line),
        _ => line,
    };
    let broken = note
        .entry
        .as_ref()
        .zip(index)
        .filter(|_| note.owner != Owner::Builtin)
        .map_or(0, |(entry, index)| {
            index.broken_link_count(&entry.body, &crate::lookup::NoteFile::of(entry))
        });
    let faults = note
        .entry
        .as_ref()
        .map_or(0, |entry| crate::roll_table::fault_count(&entry.body));
    if faults > 0 {
        format!(
            "{} {} · {subtitle}",
            icons::WARN,
            design::count(faults, "table fault", "table faults")
        )
    } else if broken > 0 {
        // One fault gets one mark: when the file's every counted problem is a missing link,
        // the links' count is its only cause.
        let needs_fixing = format!("{} {NEEDS_FIXING} · ", icons::WARN);
        let rest = subtitle
            .strip_prefix(&needs_fixing)
            .filter(|_| loaded.link_faults_only.contains(&Loaded::file_key(note)))
            .unwrap_or(subtitle);
        format!(
            "{} {} · {rest}",
            icons::WARN,
            design::count(broken, "broken link", "broken links")
        )
    } else {
        subtitle.to_owned()
    }
}

/// The empty list's sentence, and whether `Search all sources` follows it (a wider scope can find
/// more).
/// `filtered`: the entries a filter in force finds (`creatures`, `entries`), or None.
pub fn list_empty_words(
    campaigns: &Campaigns,
    scope: Scope,
    (filtered, kinds): (Option<&str>, &[Filtered]),
    searching: bool,
) -> (String, bool) {
    let wider = kinds.len() <= 1 && (filtered.is_some() || searching) && scope != Scope::All;
    let text = if filtered.is_some()
        && let [before @ .., last] = kinds
        && !before.is_empty()
    {
        // A search applies every kind's chosen facts, and an entry is of one kind: the words
        // name the kinds, so the DM knows which filter to remove.
        let names: Vec<&str> = before.iter().map(|kind| kind.plural()).collect();
        format!(
            "These filters are for {} and {}, and no entry is {}. Remove a filter.",
            names.join(", "),
            last.plural(),
            if kinds.len() == 2 {
                "both"
            } else {
                "more than one"
            }
        )
    } else if let Some(entries) = filtered
        && wider
    {
        format!(
            "No {entries} match these filters in {}. Remove a filter, or search all sources.",
            scope_name(campaigns, scope)
        )
    } else if let Some(entries) = filtered {
        format!("No {entries} match these filters. Remove a filter.")
    } else if scope == Scope::Campaign && !searching {
        "No campaign entries yet.".to_owned()
    } else if searching {
        crate::design::no_matches("entries")
    } else {
        "No entries in this section.".to_owned()
    };
    (text, wider)
}

/// A tone's icon and colour token (`gui::theme::color` turns it into a GPUI colour).
pub fn tone_parts(tone: Tone) -> (&'static str, crate::design::Color) {
    tone.parts()
}

/// A package form's reason, in its words.
fn reason_words(reason: PackageReason) -> &'static str {
    design::layout::CreateReasons::words(reason)
}

/// The words of a fault as its typed message states them, and its tone.
pub fn fault_line(fault: &LibraryFault<'_>) -> (Tone, String) {
    (
        fault.severity().tone(),
        design::outcome::fault_words(fault).as_str().to_owned(),
    )
}

// ---------------------------------------------------------------------------------------------
// The page's views.

/// The header's issues count and its menu.
pub struct Issues {
    pub word: String,
    /// A counted file cannot be read: the error tone.
    pub unreadable: bool,
    /// The faults' words, shared with the kept rows.
    pub lines: Arc<IssueLines>,
    /// A stopped read's words, after the faults'.
    pub stopped: Option<String>,
    /// Each file with broken links: its note and its words, shared with the kept rows.
    pub links: Arc<IssueLinks>,
    /// While a draft holds the open entry, no other entry opens: why.
    pub open_lock: Option<String>,
}

/// The page's header line and the line under it.
pub struct Header {
    /// `N entries`, when any.
    pub context: Option<String>,
    /// `New entry`, when it shows, with why it waits.
    pub new_entry: Option<Option<String>>,
    /// Why `Packages` waits.
    pub packages_blocked: Option<String>,
    pub issues: Option<Issues>,
    /// The setup action when no campaign is open.
    pub no_campaign: Option<&'static str>,
}

/// One row of the sections column.
pub struct SectionRow {
    pub label: &'static str,
    pub count: usize,
    pub selected: bool,
    pub section: Section,
    /// An unreadable kind, under Cannot be read.
    pub kind: Option<Section>,
}

/// A group of the sections column: its heading (none for All kinds), its count and its rows.
pub struct SectionGroup {
    pub title: &'static str,
    pub count: usize,
    pub rows: Vec<SectionRow>,
}

/// Initial name matches can appear before the text search has a final count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListHeading {
    Searching,
    Count(&'static str),
}

/// What the entry list shows above its rows when it has none.
pub enum EmptyList {
    /// A package with no entries yet (`No entries in <name> yet`), and whether the New entry
    /// form is open (it shows only the title then).
    Package { name: String, form: bool },
    /// Why nothing matches, and whether `Search all sources` follows.
    Words {
        words: String,
        wider: bool,
        incompatible: Vec<Filtered>,
    },
}

/// The list column's state this frame.
pub struct ListView {
    pub about: Option<(NoteAt, String, bool)>,
    pub groups: Vec<SectionGroup>,
    /// Explicitly opened entry outside the current shortlist, excluded from its count.
    pub outside: Option<String>,
    /// Sections with entries, shared by the full and compact index pickers.
    pub section_choices: Vec<(Section, &'static str)>,
    pub chosen_section: Option<Section>,
    pub heading: Option<ListHeading>,
    pub close_names: bool,
    pub empty: Option<EmptyList>,
    pub rows: usize,
    pub selected_row: Option<usize>,
    /// How the list moves on this draw, once (`ListMove`).
    pub list_move: Option<ListMove>,
    /// The filter bar's facts and the entries they find (`creatures`, `entries`): a search's
    /// every fact, or the section's kind's. None: the list shows no bar.
    pub filter_bar: Option<(&'static [Facet], &'static str)>,
    /// The list is hidden: a changed file or a narrow draft needs the room.
    pub list_hidden: bool,
}

/// An entry row: the note, its name, its second line and its hover.
pub struct EntryRow {
    /// The row's note, read at the press while its layout lasts.
    pub note: NoteAt,
    /// The note's number in this frame, for the row's element id only.
    pub id: usize,
    pub name: String,
    pub subtitle: String,
    pub hover: String,
    pub selected: bool,
    /// The note's entry as a row hands it on (its folder, file and id), when it has one: what a
    /// drag of the row carries and what its Copy link names.
    pub entry: Option<crate::lookup::EntryFile>,
}

/// The open note, and who opened it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct OpenNote {
    note: NoteAt,
    from: OpenedBy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum OpenedBy {
    Preview,
    Selection,
    /// A link or creation may show one entry outside the current filters.
    Link,
}

impl OpenNote {
    /// Whether the DM opened it (not the list, by itself).
    pub(crate) fn by_dm(self) -> bool {
        self.from != OpenedBy::Preview
    }

    /// `note`, opened by the DM.
    pub(crate) fn new(note: NoteAt) -> Self {
        Self {
            note,
            from: OpenedBy::Selection,
        }
    }
}

/// Resolve the open note in the current layout. Keep the catalogue borrow with
/// the index, including when a save needs to update the catalogue.
pub(super) fn selection<L: std::ops::Deref<Target = Loaded>>(
    loaded: Option<L>,
    open: Option<OpenNote>,
) -> Option<(L, usize)> {
    let loaded = loaded?;
    let at = loaded.at(open?.note)?;
    Some((loaded, at))
}

/// A file can change its id, and two files can have the same id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolbarOwner(FileId, Option<Uuid>);

/// What the reader's toolbar holds.
pub struct Toolbar {
    pub source: bool,
    pub source_label: &'static str,
    /// One creature the campaign can use, for comparison and fights.
    pub usable_creature: bool,
    /// The mode switch waits: the body states the file's fault.
    pub mode_blocked: Option<String>,
    /// Each extra: its words, what it does and why it waits.
    pub actions: Vec<(&'static str, ReaderAct, Option<String>)>,
}

/// Why `Make NPC note` waits on a creature that is not the campaign's own, with the step that
/// makes it possible.
const MAKE_NEEDS_COPY: &str =
    "Copy it to this campaign first. An NPC note links to a creature the campaign owns.";
/// Why `Make NPC note` waits with no campaign open.
const MAKE_NEEDS_CAMPAIGN: &str = "Open a campaign first. An NPC note belongs to a campaign.";

/// Why Open in World, Open in Encounters or Open in Lookup waits: another file has the
/// entry's id.
pub const OPEN_NEEDS_ONE_FILE: &str =
    "Another file has this entry’s id. Make one of them a separate entry first.";

/// How the entry list moves on its next draw. One state, so a reveal and a restore never both
/// ask.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListMove {
    /// The selected row comes into view, centred: it arrived by a link, a search or a create.
    Reveal,
    /// Back or Forward: the list shows the place the window kept for its view
    /// (`kit::list_place`), and the selected row only comes into view.
    Restore,
}

/// A reader toolbar extra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderAct {
    Copy,
    Make,
    Choose,
    /// A World note opens on the World page (`open_elsewhere`).
    OpenWorld,
    /// An encounter opens in the Encounters editor (`open_elsewhere`).
    OpenEncounter,
    /// An entry the campaign owns goes, with Undo (`delete_entry`).
    Delete,
    /// A creature opens in Lookup beside the Library, so the DM can open another one here and
    /// read the two side by side (`peek`).
    Compare,
}

/// A Library entry that the app opens on its own page, by its id (`Library::open_elsewhere`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenElsewhere {
    World(Uuid),
    Encounter(Uuid),
}

/// The owner and file line.
pub struct FileLine {
    /// The owner's status: icon, words, colour token.
    pub status: (&'static str, String, crate::design::Color),
    /// The folder and the shown path, when the owner has a folder.
    pub file: Option<(PathBuf, String)>,
    /// `moved from <folder>/`.
    pub moved_from: Option<String>,
    pub obsidian: bool,
    /// Only the folder can be shown (a deleted manifest, a file gone from disk).
    pub folder_only: bool,
}

/// The save row.
pub struct SaveRowView {
    pub word: design::save_row::SaveWord,
    pub discard: bool,
    /// A fault in the current words belongs on the same line as Invalid.
    pub problem: Option<String>,
    pub save_blocked: Option<String>,
    pub primary: bool,
}

/// A notice in the reader's body, with its one repair.
pub struct BodyNotice {
    pub tone: Tone,
    pub words: String,
    pub repair: Option<(String, Option<String>, Option<String>)>,
    /// The system's own words, under `Technical details`.
    pub details: Option<String>,
}

/// Capture the file and the exact conflict the DM saw, including its bytes.
#[derive(Clone)]
pub struct DiskView {
    pub tone: Tone,
    pub words: String,
    file: FileId,
    change: DiskChange,
}

impl DiskView {
    pub fn keep(&self) -> String {
        match &self.change {
            DiskChange::Unreadable(_) => "Try again".to_owned(),
            DiskChange::Moved { path, .. } => format!("Save my draft to {path}"),
            DiskChange::Changed(_) => crate::design::OVERWRITE_DRAFT.to_owned(),
            DiskChange::Missing => "Save my draft again".to_owned(),
        }
    }

    pub fn lose(&self) -> &'static str {
        match self.change {
            DiskChange::Missing => "Close entry and lose draft",
            _ => crate::design::RELOAD_DRAFT,
        }
    }

    pub fn details(&self) -> Option<&String> {
        self.change.fault().map(|fault| &fault.system)
    }

    pub fn disk_text(&self) -> Option<&Arc<str>> {
        match &self.change {
            DiskChange::Moved { text, .. } | DiskChange::Changed(text) => Some(text),
            DiskChange::Missing | DiskChange::Unreadable(_) => None,
        }
    }
}

/// The entry the Library's reader shows: its id and its file, by owner and path. Two files that
/// claim one id (a sync conflict's copy) are two of these. Only [`Library::reading`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    id: Uuid,
    file: FileId,
}

impl ReaderView {
    /// The entry as the reader reads it, or None when its words cannot be parsed.
    pub fn entry(&self) -> Option<&Entry> {
        self.parsed.as_ref().as_ref().ok()
    }
}

impl Reading {
    /// The entry's id: the note its links and headings are of.
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn file(&self) -> &FileId {
        &self.file
    }
}

/// A choice is valid only in the reader visit that offered it.
pub struct LinkChoices {
    opening: design::memo::Revision,
    source: Reading,
    heading: Option<String>,
    pub rows: Vec<(usize, String, Reading)>,
}

/// The reader pane this frame.
pub struct ReaderView {
    pub note: usize,
    pub key: (OwnerKey, String),
    pub title: String,
    pub subtitle: String,
    pub toolbar: Toolbar,
    pub file_line: FileLine,
    pub save_row: Option<SaveRowView>,
    pub discarded: Option<FooterLine<LibraryPress>>,
    pub duplicate: Option<FooterLine<LibraryPress>>,
    pub editable: bool,
    pub notices: Vec<BodyNotice>,
    pub disk: Option<DiskView>,
    /// The draft's words, shared: made once for each revision of the draft, so a frame that
    /// draws them copies none (`TextDraft::shared`).
    pub draft: Arc<str>,
    pub link_choices: Option<Arc<LinkChoices>>,
    /// The entry as the reader reads it (the draft's words while one is open), parsed once for
    /// each revision of the draft and shared, so a frame copies none ([`Self::entry`]); with the
    /// note's name and where it comes from, for the entry reader.
    pub parsed: ParsedDraft,
    pub name: String,
    pub origin: ReaderOrigin,
    /// The draft's line a repair puts the caret on (a parse fault's line, or the missing link's
    /// row Campaign sent here), 1-based.
    pub repair_line: Option<usize>,
}

/// Where the open entry comes from: its path, its owner's label, and
/// whether it is built in.
pub struct ReaderOrigin {
    pub path: String,
    pub owner: String,
    pub builtin: bool,
}

/// Where the Markdown editor puts the caret when it takes the keyboard (`editor_pane`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorFocus {
    /// The keyboard only; the caret stays where it was (`focus_markdown`).
    Keep,
    /// The caret at this byte, the start of the repair's line (`focus_repair`).
    Caret(usize),
}

/// Where an entry's own words start in its Markdown: past a byte-order mark, the properties (the
/// front matter between `---` lines), the blank lines after them and the title heading, so Edit
/// Markdown opens on the words the DM writes, not on `splat_id`. Lines end in `\n` or `\r\n`; a
/// closing `---` may end the file. 0 when the text has no properties.
pub fn body_start(text: &str) -> usize {
    let bom = if text.starts_with('\u{feff}') {
        '\u{feff}'.len_utf8()
    } else {
        0
    };
    let is_rule = |line: &str| line.trim_end_matches(['\r', '\n']) == "---";
    let mut lines = text[bom..].split_inclusive('\n');
    let mut at = bom;
    match lines.next() {
        Some(line) if is_rule(line) => at += line.len(),
        _ => return 0,
    }
    // The properties, through their closing rule.
    loop {
        let Some(line) = lines.next() else {
            return 0;
        };
        at += line.len();
        if is_rule(line) {
            break;
        }
    }
    let mut skipped_title = false;
    for line in lines {
        let blank = line.trim().is_empty();
        let title = !skipped_title && line.starts_with("# ");
        if !blank && !title {
            break;
        }
        skipped_title |= title;
        at += line.len();
    }
    at.min(text.len())
}

impl Library {
    /// Whether the Library is loading.
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    /// Whether the catalogue is loaded.
    pub fn loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// What the reader's related, feature and spell links open: the Library's own notes, by
    /// their place (`open_link`).
    pub fn links(&self) -> Option<&dyn crate::library::view::Links> {
        self.loaded
            .as_ref()
            .map(|loaded| loaded as &dyn crate::library::view::Links)
    }

    /// A failed load with nothing loaded: its fault's tone and words.
    pub fn load_fault(&self) -> Option<(Tone, String)> {
        if self.loaded.is_some() {
            return None;
        }
        self.error
            .as_ref()
            .map(|error| fault_line(&LibraryFault::from(error)))
    }

    /// Whether the open note's file changed on disk (the comparison owns the pane).
    pub fn disk_changed(&self) -> bool {
        self.disk_change.is_some()
    }

    /// Whether Edit Markdown is open.
    pub fn source_open(&self) -> bool {
        self.source
    }

    /// Which form shows in the reader's place: the package form, the New entry form or none.
    pub fn forms(&self) -> (bool, bool) {
        (self.form == Form::Packages, self.form == Form::Entry)
    }

    /// The open note, while the notes keep the layout it was opened in.
    pub fn selected(&self) -> Option<usize> {
        selection(self.loaded.as_ref(), self.open_note).map(|(_, at)| at)
    }

    /// Note `at` of the notes as they are now is the open note (None: no note is open).
    pub(crate) fn set_open(&mut self, at: Option<usize>) {
        self.dismiss_links();
        self.cancel_restore();
        self.open_note = at
            .zip(self.loaded.as_ref())
            .map(|(at, l)| OpenNote::new(l.note_at(at)));
    }

    pub(crate) fn followed_entry(&mut self) {
        if let Some(open) = self.open_note.as_mut() {
            open.from = OpenedBy::Link;
        }
    }

    fn end_exception(&mut self) {
        if let Some(open) = self.open_note.as_mut()
            && open.from == OpenedBy::Link
        {
            open.from = OpenedBy::Selection;
        }
    }

    /// A press, scroll or keyboard action on the preview makes it a history stop.
    pub fn use_reader(&mut self) {
        if let Some(open) = self.open_note.as_mut()
            && open.from == OpenedBy::Preview
        {
            open.from = OpenedBy::Selection;
        }
    }

    /// Carry the file and its selection through the gap between catalogues.
    pub(super) fn remember_selection(&mut self) {
        self.reselect = match self.open_after_load.take() {
            Some(file) => Some((file, OpenedBy::Link)),
            None => self
                .open_file_id()
                .zip(self.open_note.map(|open| open.from)),
        };
    }

    /// A load: the open note is note `at` of the new notes (None: its file is gone). Who opened
    /// it stays.
    pub(crate) fn reopen(&mut self, at: Option<usize>) {
        self.set_open(at);
        if let (Some(open), Some((_, from))) = (&mut self.open_note, self.reselect.take()) {
            open.from = from;
        }
    }

    /// The notes changed (`applied`): the open note goes where the change moved it.
    pub(crate) fn follow(&mut self, applied: &Applied) {
        self.open_note = self.open_note.and_then(|open| {
            Some(OpenNote {
                note: applied.follow(open.note)?,
                ..open
            })
        });
    }

    /// The open entry's draft.
    pub fn draft_text(&self) -> &str {
        self.draft.as_str()
    }

    pub fn search_text(&self) -> &str {
        &self.search
    }

    /// The file of row `row` of the list's matches, in one step: the row's id for the place the
    /// window keeps.
    pub fn row_file(&self, row: usize) -> Option<(OwnerKey, &str)> {
        let loaded = self.loaded.as_ref()?;
        let note = &loaded.notes[self.matches.as_ref()?.1.note(row)?];
        Some((note.owner.key(), note.path.as_str()))
    }

    /// The facts the list filters by now, and the entries they find: in a search every fact
    /// (`entries`); in Creatures, Spells or Items that kind's facts. None elsewhere: the list
    /// shows no bar and filters by nothing. The one rule for the bar, the list and its words.
    fn filter_facts(&self) -> Option<(&'static [Facet], &'static str)> {
        if self.section == Section::All || !self.search.trim().is_empty() {
            return Some((&Facet::ALL, "entries"));
        }
        self.section
            .filtered()
            .map(|filtered| (filtered.facets(), filtered.plural()))
    }

    /// The filter in force: the part of the kept filter that the list's facts name
    /// (`filter_facts`). The bar shows it and the list filters by it.
    pub fn filter(&self) -> Filter {
        if !self.search.trim().is_empty() {
            self.search_filter.clone()
        } else if self.section == Section::All {
            self.all_filter.clone()
        } else {
            self.filter_facts()
                .map_or_else(Filter::default, |(facts, _)| self.filter.part(facts))
        }
    }

    /// Search and All kinds have their own choices. A section keeps just its own facts.
    pub fn set_filter(&mut self, part: Filter) {
        self.end_exception();
        if !self.search.trim().is_empty() {
            self.search_filter = part;
        } else if self.section == Section::All {
            self.all_filter = part;
        } else if let Some((facts, _)) = self.filter_facts() {
            self.filter.set_part(facts, part);
        }
    }

    /// Keep just the chosen kind’s facts and the typed words.
    pub fn keep_kind(&mut self, kind: Filtered) {
        self.set_filter(self.filter().part(kind.facets()));
        if self.section != Section::All && self.section.filtered() != Some(kind) {
            self.choose_section(Section::All, None);
        }
    }

    /// The filter menu's choices: each fact's values among the entries in scope, with how many
    /// have each. Asked only while the menu is open; the index keeps them from change to change
    /// and shares them (`LibraryIndex::choices`). The menu shows the facts in force
    /// (`filter_facts`).
    pub fn filter_choices(&self) -> std::sync::Arc<splat::content::creature_filter::Choices> {
        self.loaded
            .as_ref()
            .map_or_else(Default::default, |loaded| {
                loaded.index().choices(self.scope)
            })
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    pub fn section(&self) -> Section {
        self.section
    }

    /// The scope's notes, counted (the index's count).
    pub fn total(&self) -> usize {
        self.loaded
            .as_ref()
            .map_or(0, |loaded| loaded.index().total(self.scope))
    }

    /// An empty list keeps its reader while a draft or a file decision needs it.
    pub fn empty_scope(&self) -> bool {
        self.loaded.is_some()
            && self.scope == Scope::Campaign
            && self.total() == 0
            && !self.dirty()
            && self.disk_change.is_none()
    }

    /// The open draft's lock for the page's own acts (`draft_reason`), or the load's.
    pub fn page_locked(&self) -> Option<&'static str> {
        self.draft_reason().or(self
            .pending
            .is_some()
            .then_some("Wait for the Library to load."))
    }

    /// The header and Ctrl+N must leave a draft or changed file in view.
    pub fn new_entry_blocked(&self, campaigns: &Campaigns) -> Option<String> {
        self.page_locked().map(str::to_owned).or_else(|| {
            Places::of(campaigns)
                .create()
                .map(|reason| reason.as_str().to_owned())
        })
    }

    /// The header line (`show`'s `TitleLine`) and the no-campaign line under it.
    pub fn header(
        &self,
        campaigns: &Campaigns,
        index: Option<&Arc<crate::lookup::ContentIndex>>,
        wide: bool,
    ) -> Header {
        let total = self.total();
        let locked = self.page_locked();
        let stopped_reading = self.stopped_reading();
        let open_lock = if self.disk_change.is_none() {
            self.edit_blocker().or_else(|| locked.map(str::to_owned))
        } else {
            locked.map(str::to_owned)
        };
        // The rows are kept with the link index's generation: a quiet frame makes none.
        let issues = self
            .loaded
            .as_ref()
            .map(|loaded| loaded.issue_rows(index))
            .filter(|rows| {
                !rows.lines.is_empty() || !rows.links.is_empty() || stopped_reading.is_some()
            })
            .map(|rows| Issues {
                word: design::count(
                    rows.files_to_fix(stopped_reading.as_ref().map(|(file, _)| file)),
                    "file needs fixing",
                    "files need fixing",
                ),
                unreadable: self
                    .loaded
                    .as_ref()
                    .is_some_and(|loaded| loaded.unreadable_counted)
                    || stopped_reading.is_some(),
                lines: Arc::clone(&rows.lines),
                stopped: stopped_reading.as_ref().map(|(_, text)| text.clone()),
                links: Arc::clone(&rows.links),
                open_lock,
            });
        let no_campaign = campaigns.active_campaign().is_none().then(|| {
            if campaigns.all().is_empty() {
                "Add campaign"
            } else {
                "Open a campaign"
            }
        });
        Header {
            context: (total > 0 && wide).then(|| design::count(total, "entry", "entries")),
            new_entry: (!(self.scope == Scope::Campaign && total == 0))
                .then(|| self.new_entry_blocked(campaigns)),
            packages_blocked: locked.map(str::to_owned),
            issues,
            no_campaign,
        }
    }

    /// An open draft's file that stopped reading: its file and its short cause.
    fn stopped_reading(&self) -> Option<(FileId, String)> {
        let fault = self.disk_change.as_ref()?.fault()?;
        let (loaded, at) = selection(self.loaded.as_ref(), self.open_note)?;
        let note = &loaded.notes[at];
        Some((
            Loaded::file_key(note),
            format!("{}: {}", loaded.file_label(note), fault.cause()),
        ))
    }

    // -----------------------------------------------------------------------------------------
    // The header's acts.

    /// `New entry` in the header.
    pub fn open_new_entry(&mut self) {
        self.start_entry();
        self.focus_new_name = true;
    }

    /// `Manage packages…`: the package form opens, or closes.
    pub fn toggle_package_form(&mut self) {
        if self.form == Form::Packages {
            self.close_package_form();
        } else if self.page_locked().is_none() {
            self.open_package_form(PackageFocus::Name);
        }
    }

    /// A file of the issues menu, against the link index `index`.
    pub fn open_broken(
        &mut self,
        link: IssueLink,
        index: Option<&Arc<crate::lookup::ContentIndex>>,
    ) {
        // A draft or a load may have started since the menu opened.
        if self.page_locked().is_some() {
            return;
        }
        let Some(loaded) = &self.loaded else { return };
        let Some(at) = loaded.issue_note(link, index) else {
            return;
        };
        let note = &loaded.notes[at];
        if note.is_manifest()
            && let Owner::Package(module) = &note.owner
        {
            self.scope = Scope::Package(module.id);
        }
        self.open_entry(at);
    }

    /// `Add campaign` under the header.
    pub fn ask_for_settings(&mut self) {
        self.wants_settings = true;
    }

    // -----------------------------------------------------------------------------------------
    // The list.

    /// The list's work for this frame, after `begin` (as `show` does it between the header and
    /// the columns): the scope's counts, the scope notice's end, the matches, and the selection
    /// that follows the list. None while nothing is loaded.
    pub fn list_view(
        &mut self,
        campaigns: &Campaigns,
        index: Option<&crate::lookup::ContentIndex>,
        compact: bool,
        width: f32,
    ) -> Option<ListView> {
        let loaded = self.loaded.as_ref()?;
        // Every count, the About row and the matches come from the index: a frame reads no
        // note of the list.
        let notes = loaded.index();
        let dirty = self.dirty();
        let scope = self.scope;
        let counts = notes.section_counts(scope);
        let count_of = |section: Section| {
            counts
                .iter()
                .find(|(s, _)| *s == section)
                .map_or(0, |(_, n)| *n)
        };
        let searching = !self.search.trim().is_empty();
        let about_open = self.about_open();
        let about = match scope {
            Scope::Package(package) => notes.about(package).map(|at| {
                let note = &loaded.notes[at];
                (
                    loaded.note_at(at),
                    note.about_label(loaded.has_problem(note)),
                    about_open,
                )
            }),
            _ => None,
        };
        // The matches, kept by what they were found for: the index, the scope, the section,
        // the words and the filter.
        let query = self.search.trim().to_lowercase();
        let filter = self.filter();
        let filtering = !filter.is_empty();
        let found_for = |kept: &ListQuery| {
            kept.scope == scope
                && kept.section == self.section
                && kept.unreadable_kind == self.unreadable_kind
                && kept.words == query
                && kept.filter == filter
        };
        if self.list_move == Some(ListMove::Restore)
            && self
                .matches
                .as_ref()
                .is_some_and(|(kept, _)| !found_for(kept))
        {
            // A new query supersedes Back's request for the previous one.
            self.list_move = None;
            self.restore_list = None;
        }
        let keep = self.matches_scope == Some(scope)
            && self
                .matches
                .as_ref()
                .is_some_and(|(kept, found)| found_for(kept) && found.of(notes));
        if !keep || self.body_search.busy() {
            // A new scope shows the selected row, unless Back or Forward already asked for the
            // place the DM left (`ListMove::Restore`).
            if self.matches_scope != Some(scope) && self.list_move != Some(ListMove::Restore) {
                self.list_move = Some(ListMove::Reveal);
            }
            self.matches_scope = Some(scope);
            let place = (scope, self.section, self.unreadable_kind);
            if let Some(found) = self.body_search.find(
                self.search_context.as_ref(),
                loaded,
                place,
                &query,
                &filter,
                keep,
            ) {
                let kept = ListQuery {
                    scope,
                    section: self.section,
                    unreadable_kind: self.unreadable_kind,
                    words: query.clone(),
                    filter,
                };
                self.matches = Some((kept, Arc::new(found)));
                self.selected_row = None;
            }
        }
        let mut groups = Vec::new();
        for &(group, sections) in Section::GROUPS {
            if sections.iter().all(|section| count_of(*section) == 0) {
                continue;
            }
            let mut rows = Vec::new();
            for &section in sections {
                let count = count_of(section);
                if count == 0 {
                    continue;
                }
                if section == Section::Unreadable {
                    for &(kind, count) in notes.unreadable_counts(scope) {
                        if count == 0 {
                            continue;
                        }
                        rows.push(SectionRow {
                            label: if kind == Section::Unreadable {
                                "Entries"
                            } else {
                                kind.label()
                            },
                            count,
                            selected: !about_open
                                && self.section == section
                                && self.unreadable_kind == Some(kind),
                            section,
                            kind: Some(kind),
                        });
                    }
                    continue;
                }
                rows.push(SectionRow {
                    label: section.label(),
                    count,
                    selected: self.section == section && !about_open,
                    section,
                    kind: None,
                });
            }
            groups.push(SectionGroup {
                title: group,
                count: sections.iter().map(|section| count_of(*section)).sum(),
                rows,
            });
        }
        let section_choices = Section::GROUPS
            .iter()
            .flat_map(|(_, sections)| sections.iter().copied())
            .filter(|section| count_of(*section) > 0)
            .map(|section| (section, section.label()))
            .collect();
        let matches = &self.matches.as_ref().unwrap().1;
        let pending = self.body_search.busy();
        // Keep the reader in sync with the visible list without dropping an unsaved draft.
        let whole_catalogue = self.section == Section::All && query.is_empty() && !filtering;
        let selected = self.selected();
        if self.selected_row.map(|(at, _)| at) != selected {
            self.selected_row = selected.map(|at| {
                #[cfg(test)]
                super::ROW_SEARCHES.with(|searches| searches.set(searches.get() + 1));
                (at, matches.row_of(at))
            });
        }
        let listed = self.selected_row.and_then(|(_, row)| row).is_some();
        let outside = selected
            .filter(|&i| {
                self.open_note
                    .is_some_and(|open| open.from == OpenedBy::Link)
                    && !loaded.notes[i].is_manifest()
                    && !listed
            })
            .map(|i| loaded.notes[i].name().to_owned());
        let mut select = None;
        if !dirty
            && self.disk_change.is_none()
            && !pending
            && !about_open
            && outside.is_none()
            && !listed
        {
            // A name found only with a typo is a guess. It does not open by itself.
            select = matches
                .note(0)
                .filter(|_| !whole_catalogue && matches.typo_from() > 0);
            if select.is_none() {
                self.open_note = None;
                self.selected_row = None;
                self.draft.clear();
            }
        }
        let list_hidden = self.disk_change.is_some() || (width < 680.0 && (dirty || self.source));
        let heading = if pending {
            Some(ListHeading::Searching)
        } else if searching {
            Some(ListHeading::Count("Search results"))
        } else if filtering {
            Some(ListHeading::Count("Matches"))
        } else if compact && self.section != Section::All {
            Some(ListHeading::Count(self.section.label()))
        } else {
            None
        };
        let empty = (!pending && matches.is_empty()).then(|| match scope {
            Scope::Package(id) if !searching && !notes.has_entries(id) => EmptyList::Package {
                name: campaigns
                    .modules()
                    .iter()
                    .find(|m| m.id == id)
                    .map_or("this package", |m| m.name.as_str())
                    .to_owned(),
                form: self.form == Form::Entry,
            },
            _ => {
                let filtered = self
                    .filter_facts()
                    .map(|(_, entries)| entries)
                    .filter(|_| filtering);
                let kinds = self.filter().kinds();
                let wrong_section = matches!(kinds.as_slice(), [kind]
                    if self.section != Section::All && self.section.filtered() != Some(*kind));
                let (words, wider) = if wrong_section {
                    (
                        format!(
                            "These filters are for {}. Search all kinds or remove the filters.",
                            kinds[0].plural()
                        ),
                        false,
                    )
                } else {
                    list_empty_words(campaigns, scope, (filtered, &kinds), searching)
                };
                EmptyList::Words {
                    words,
                    wider,
                    incompatible: if kinds.len() > 1 || wrong_section {
                        kinds
                    } else {
                        Vec::new()
                    },
                }
            }
        });
        let rows = matches.len();
        let close_names = !pending && searching && !matches.is_empty() && matches.typo_from() == 0;
        let filter_bar = self.filter_facts();
        if let Some(i) = select {
            self.select_match(i);
            self.selected_row = Some((i, Some(0)));
            // The list opened it by itself: no act of the DM's (`end_remove_on_selection`).
            if let Some(open) = &mut self.open_note {
                open.from = OpenedBy::Preview;
            }
        }
        let selected_row = self.selected_row.and_then(|(_, row)| row);
        // A saved top row can be a text match that the early list lacks.
        let list_move = match self.list_move {
            Some(ListMove::Restore) if pending => None,
            _ => self
                .list_move
                .take()
                .filter(|step| *step == ListMove::Restore || selected_row.is_some()),
        };
        self.list_hidden = list_hidden;
        let _ = index;
        Some(ListView {
            about,
            groups,
            outside,
            section_choices,
            chosen_section: (!about_open).then_some(self.section),
            heading,
            close_names,
            empty,
            rows,
            selected_row,
            list_move,
            filter_bar,
            list_hidden,
        })
    }

    pub fn list_is_empty(&self) -> bool {
        self.matches
            .as_ref()
            .is_some_and(|(_, found)| found.is_empty())
    }

    /// The list's rows by their notes, as the entry list's keys read them (`ListRows`): one
    /// clone of the matches' handle.
    pub fn list_rows(&self) -> Option<ListRows> {
        Some(ListRows {
            found: Arc::clone(&self.matches.as_ref()?.1),
            layout: self.loaded.as_ref()?.note_at(0).layout(),
        })
    }

    /// The note and entry of a list row's id (`ListRows::id`), while its layout lasts.
    pub fn listed_note(&self, id: &str) -> Option<(NoteAt, Option<crate::lookup::EntryFile>)> {
        let loaded = self.loaded.as_ref()?;
        let at = ListRows::note_of(id, loaded.note_at(0).layout())?;
        let note = loaded.notes.get(at)?;
        Some((loaded.note_at(at), entry_file(note)))
    }

    /// The reader and row share the same rule. The revision keeps an open menu
    /// from acting on a newer version after a refresh.
    pub fn delete_version(&self, row: NoteAt) -> Option<design::memo::Revision> {
        let loaded = self.loaded.as_ref()?;
        Self::deletable_version(&loaded.notes[loaded.at(row)?])
    }

    fn deletable_version(note: &Note) -> Option<design::memo::Revision> {
        (matches!(note.owner, Owner::Campaign(_)) && note.entry.is_some())
            .then(|| note.text.revision())
    }

    pub fn delete_row(&mut self, row: NoteAt, revision: design::memo::Revision) {
        if self.page_locked().is_some() || self.delete_version(row) != Some(revision) {
            return;
        }
        self.press_entry(row);
        self.delete_entry();
    }

    /// Row `row` of the list's matches.
    pub fn entry_row(
        &self,
        row: usize,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Option<EntryRow> {
        let loaded = self.loaded.as_ref()?;
        let found = &self.matches.as_ref()?.1;
        let i = found.note(row)?;
        let note = &loaded.notes[i];
        let mut subtitle = row_subtitle(loaded, note, &loaded.subtitles()[i], self.scope, index);
        if note.error.is_some() && self.selected() == Some(i) && self.dirty() {
            subtitle = format!("On disk · {subtitle}");
        }
        let mut hover = format!("{}\n{}\n{}", note.name(), subtitle, note.path);
        if let Some(words) = found.excerpt(i, note) {
            hover.push('\n');
            hover.push_str(words);
            // A warning or a folder that distinguishes two owners keeps its place.
            if !subtitle.contains(icons::WARN)
                && !subtitle.contains(icons::ERROR)
                && !subtitle.ends_with('/')
            {
                let owner = match &note.owner {
                    Owner::Builtin => BUILTIN_SHORT,
                    owner => owner.source(),
                };
                let kind = subtitle.split(" · ").next().unwrap_or(&subtitle);
                subtitle = if subtitle.contains(&format!(" · {owner}")) {
                    format!("{kind} · {owner} · {words}")
                } else {
                    format!("{kind} · {words}")
                };
            }
        } else if let Some(facts) = loaded.facets()[i].as_ref()
            && let Some((label, value)) = found.matched_fact(note, facts)
            && !subtitle.ends_with('/')
        {
            let detail = format!(" · {label}: {value}");
            subtitle.push_str(&detail);
            hover.push_str(&detail);
        }
        Some(EntryRow {
            note: loaded.note_at(i),
            id: i,
            name: note.name().to_owned(),
            hover,
            subtitle,
            selected: self.selected() == Some(i),
            entry: entry_file(note),
        })
    }

    /// An explicit choice shows the reader without discarding either form's fields.
    pub(super) fn select(&mut self, i: usize) {
        self.form = Form::Closed;
        self.select_match(i);
    }

    /// A match the list selects automatically leaves the form on screen.
    fn select_match(&mut self, i: usize) {
        self.set_open(Some(i));
        let _ = self
            .draft
            .replace(self.loaded.as_ref().unwrap().notes[i].text.as_str());
        self.error = None;
        self.source = false;
    }

    /// A press on an entry row: it opens, or, while a draft is open, it opens beside the draft
    /// in Lookup.
    pub fn press_entry(&mut self, note: NoteAt) {
        // A row drawn before a load or a Remove names no note now: the press does nothing.
        let Some(i) = self.loaded.as_ref().and_then(|loaded| loaded.at(note)) else {
            return;
        };
        if self.dirty() {
            self.peek_file(i);
        } else {
            self.select(i);
        }
    }

    /// A Library preview always carries the exact file. Only a link whose
    /// entry is outside this catalogue may ask Lookup to resolve a bare ID.
    pub(super) fn peek_file(&mut self, index: usize) {
        let note = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.notes.get(index));
        self.peek = note.and_then(entry_file).map(Peek::File);
        if self.peek.is_none()
            && let Some(note) = note
        {
            self.error = Some(PageError::Own(crate::sentence!(
                "Save or discard the open draft to inspect {}. Lookup cannot read this file.",
                note.path
            )));
        }
    }

    pub fn peek_id(&self) -> Option<Uuid> {
        self.peek.as_ref().map(Peek::id)
    }

    pub fn take_peek(&mut self) -> Option<Peek> {
        self.peek.take()
    }

    /// The scope drop-down's choices: each scope and its words, the chosen one, and where the
    /// second group starts.
    pub fn scope_choices(&self, campaigns: &Campaigns) -> (Vec<(Scope, String)>, Scope, usize) {
        let campaign = campaigns.active_id().is_some();
        let mut choices = Vec::new();
        if campaign {
            choices.push((Scope::Uses, scope_name(campaigns, Scope::Uses)));
        }
        choices.push((Scope::All, scope_name(campaigns, Scope::All)));
        let group = choices.len();
        choices.push((Scope::Builtin, BUILTIN_NAME.to_owned()));
        for (module, label) in campaigns.labeled_packages() {
            choices.push((Scope::Package(module.id), label));
        }
        if campaign {
            choices.push((Scope::Campaign, scope_name(campaigns, Scope::Campaign)));
        }
        let chosen = choices
            .iter()
            .find(|(key, _)| *key == self.scope)
            .unwrap_or(&choices[0])
            .0;
        (choices, chosen, group)
    }

    /// A scope from the drop-down. Choosing here never changes the active campaign; the
    /// selected entry stays if it is in the scope, and a draft always stays.
    pub fn choose_scope(&mut self, scope: Scope) {
        if scope != self.scope {
            self.end_exception();
            self.section = Section::All;
            self.unreadable_kind = None;
        }
        self.scope = scope;
    }

    /// A section row (or the compact drop-down): with an unreadable `kind` under Cannot be read.
    pub fn choose_section(&mut self, section: Section, kind: Option<Section>) {
        self.end_exception();
        if self.about_open() && !self.dirty() && self.disk_change.is_none() {
            self.set_open(None);
            self.draft.clear();
        }
        self.section = section;
        self.unreadable_kind = kind;
    }

    /// Whether the package's About is open in its own scope.
    fn about_open(&self) -> bool {
        let Some(loaded) = &self.loaded else {
            return false;
        };
        self.selected().is_some_and(|at| {
            loaded.notes[at].is_manifest()
                && matches!(self.scope, Scope::Package(id) if loaded.notes[at].owner.is_package(id))
        })
    }

    /// The About row: the package's manifest opens.
    pub fn open_about(&mut self, note: NoteAt) {
        if self.dirty() {
            self.error = Some(PageError::Own(crate::sentence!(
                "Save or discard the open draft to read the package details."
            )));
            return;
        }
        let Some(loaded) = &self.loaded else {
            return;
        };
        // A row drawn before a load or a Remove names no note now: the press does nothing.
        let Some(index) = loaded.at(note) else {
            return;
        };
        self.select(index);
        self.section = Section::All;
        self.unreadable_kind = None;
    }

    /// The search field's words. Clear empties them; nothing else resets.
    pub fn set_search(&mut self, words: &str) {
        self.end_exception();
        if self.search.trim().is_empty() && !words.trim().is_empty() {
            self.search_filter = self.filter();
        }
        self.search = words.to_owned();
    }

    /// `Search all sources`: the same words and filters, in the widest scope.
    pub fn search_everything(&mut self) {
        self.scope = Scope::All;
    }

    /// The empty campaign scope's link: the entries the campaign can use.
    pub fn show_usable(&mut self) {
        self.scope = Scope::Uses;
    }

    /// Start a new entry, keeping an existing draft.
    fn start_entry(&mut self) {
        // Creation may widen a filter. Back must return to this list, even when
        // its open entry was only the first match.
        self.use_reader();
        self.form = Form::Entry;
        self.ensure_new_kind();
    }

    fn ensure_new_kind(&mut self) {
        if self.new_entry.kind.is_empty() {
            self.new_entry.kind = "creature".into();
            self.new_entry.folder = kind_folder(&self.new_entry.kind).into();
        }
    }

    /// The empty package's `New entry`: a creature, in its folder.
    pub fn start_package_entry(&mut self) {
        self.open_new_entry();
    }

    /// Whether a field asked for the keyboard (a form that opened), once.
    pub fn take_focus_new_name(&mut self) -> bool {
        std::mem::take(&mut self.focus_new_name)
    }

    pub fn open_package_form(&mut self, focus: PackageFocus) {
        self.form = Form::Packages;
        self.package_focus = Some(focus);
    }

    pub fn take_package_focus(&mut self) -> Option<PackageFocus> {
        self.package_focus.take()
    }

    /// Whether the editor asked for the keyboard (a repair, a new creature, Ctrl+J's way back),
    /// and where its caret goes. A new creature starts in the blank Armor Class cell. A repair
    /// with no line to go to takes nothing.
    pub fn take_editor_focus(
        &mut self,
        repair_line: Option<usize>,
        returning: bool,
    ) -> Option<EditorFocus> {
        let mut focus = std::mem::take(&mut self.focus_markdown).then_some(EditorFocus::Keep);
        let mode_change = std::mem::take(&mut self.focus_body);
        if mode_change {
            focus = Some(if returning {
                EditorFocus::Keep
            } else {
                EditorFocus::Caret(body_start(self.draft.as_str()))
            });
        }
        if std::mem::take(&mut self.focus_repair)
            && (!returning || !mode_change || self.focus_line.is_some())
            && let Some(line) = self.focus_line.take().or(repair_line)
        {
            let at = self
                .draft
                .lines()
                .take(line.saturating_sub(1))
                .map(|line| line.len() + 1)
                .sum::<usize>()
                .min(self.draft.len());
            focus = Some(EditorFocus::Caret(at));
        }
        if std::mem::take(&mut self.focus_hp) {
            let words = self.draft.as_str();
            let cell = "| Armor Class | ";
            let at = words
                .find(cell)
                .map_or_else(|| body_start(words), |at| at + cell.len());
            focus = Some(EditorFocus::Caret(at));
        }
        focus
    }

    /// `new_folder_choices`, read only when the destination's root or the kind differ from
    /// `kept` (the root and kind the open menu read last): None when the kept ones still hold.
    pub fn new_folder_choices_if(
        &self,
        campaigns: &Campaigns,
        kept: Option<(&Path, &str)>,
    ) -> Option<(PathBuf, Vec<String>)> {
        let owner = self.new_place_now(campaigns)?;
        let root = owner.root()?;
        if kept.is_some_and(|(at, kind)| at == root && kind == self.new_entry.kind) {
            return None;
        }
        let folders = folder_choices(root, Some(&self.new_entry.kind));
        Some((root.to_path_buf(), folders))
    }

    /// The New entry form's kind.
    pub fn new_kind(&self) -> &str {
        &self.new_entry.kind
    }

    // -----------------------------------------------------------------------------------------
    // Footers.

    /// The footer of a pane with no reader (a form, the empty campaign scope): `form_messages`.
    pub fn form_footer(
        &self,
        frame: &PaneFrame,
        campaigns: &Campaigns,
    ) -> Vec<FooterLine<LibraryPress>> {
        self.form_messages(frame, campaigns).into_plain()
    }

    /// The empty reader's footer: Remove's notice and the page's results and error.
    pub fn empty_reader_footer(
        &self,
        frame: &PaneFrame,
        campaigns: &Campaigns,
    ) -> Vec<FooterLine<LibraryPress>> {
        let results = self.reader_results(campaigns);
        let mut messages = Messages::new();
        self.page_messages(frame, &mut messages, &results, campaigns, None);
        page_faults(&mut messages, &[self.error.as_ref()]);
        messages.into_plain()
    }

    /// The reader's kept results and its lock (`editor_pane`'s `ReaderResults`).
    fn reader_results(&self, campaigns: &Campaigns) -> ReaderResults {
        ReaderResults {
            package_use: self.kept.package_use().is_some_and(|undo| {
                campaigns
                    .original_campaign(undo.campaign.id, &undo.campaign.path)
                    .is_ok()
            }),
            manifest: self.kept.manifest().is_some(),
            locked: self.undo_lock(),
            identities: true,
        }
    }

    pub(super) fn undo_lock(&self) -> Option<&'static Sentence> {
        if self.disk_change.is_some() {
            Some(&CHANGED_FILE_FIRST)
        } else if self.dirty() {
            Some(&UNDO_WAITS_FOR_DRAFT)
        } else {
            None
        }
    }

    /// Inspect only the files this Undo deletes. An unsaved change to an open
    /// roster cannot release a creature still named in a saved encounter or group.
    fn roster_refusal(
        &self,
        press: &Press<LibraryPress>,
        uses: impl Fn(Uuid) -> bool,
    ) -> Option<PageError> {
        if press.id != LibraryPress::Undo {
            return None;
        }
        let ticket = press.ticket.as_ref()?;
        let made = match self.kept.kind_by(ticket)? {
            KeptKind::Made => &self.kept.made()[self.kept.made_at(ticket)?].made,
            KeptKind::Copy => &self.kept.copies()[self.kept.copy_at(ticket)?].made,
            _ => return None,
        };
        let files = made.act().files();
        // An encounter copied together with its creatures will itself go away.
        let changing = files.iter().map(|file| file.path.as_path()).collect();
        files.iter()
            .filter(|file| file.before.is_none())
            .filter_map(|file| crate::content_workspace::note_id(&file.after))
            .find_map(|id| {
                if uses(id) {
                    return Some(Self::roster_warning());
                }
                let path = self.loaded.as_ref()?.roster_using(id, &changing)?;
                Some(PageError::Own(crate::sentence!(
                    "The saved roster in {} uses this creature. Remove it from that roster and save before trying again.",
                    path
                )))
            })
    }

    pub fn roster_changed(&mut self) {
        if self.error == Some(Self::roster_warning()) {
            self.error = None;
        }
    }

    fn roster_warning() -> PageError {
        PageError::Own(crate::sentence!(
            "The open roster uses this creature. Undo the addition or remove the creature from the roster first."
        ))
    }

    /// Unit fixtures without a roster exercise the same footer route.
    #[cfg(test)]
    pub(super) fn press_footer(
        &mut self,
        press: Press<LibraryPress>,
        ctx: &StateContext,
        campaigns: &mut Campaigns,
    ) {
        self.press_with_roster(press, ctx, campaigns, |_| false);
    }

    /// A press in any Library footer, as `show` and `editor_pane` act on it: the empty reader's
    /// Undo remove, the editor's own presses, and the page's.
    pub fn press_with_roster(
        &mut self,
        press: Press<LibraryPress>,
        ctx: &StateContext,
        campaigns: &mut Campaigns,
        uses: impl Fn(Uuid) -> bool,
    ) {
        if let Some(error) = self.roster_refusal(&press, uses) {
            self.error = Some(error);
            return;
        }
        let kind = press
            .ticket
            .as_ref()
            .and_then(|ticket| self.kept.kind_by(ticket));
        match (&press.id, kind) {
            (LibraryPress::Undo, Some(KeptKind::NewDraft)) => {
                if !self.entry_draft()
                    && self
                        .kept
                        .new_draft()
                        .is_some_and(|(campaign, _)| *campaign == campaigns.active_id())
                    && let Some((_, draft)) = self.kept.take_new_draft()
                {
                    self.new_entry = draft;
                    self.new_error = None;
                    self.open_new_entry();
                }
            }
            (LibraryPress::Undo, Some(KeptKind::PackageDraft)) => {
                if self.can_restore_package(campaigns)
                    && let Some((_, draft)) = self.kept.take_package_draft()
                {
                    self.package.creation = draft;
                    if self.page_locked().is_none() && !self.package.naming {
                        self.open_package_form(PackageFocus::Name);
                    }
                }
            }
            (LibraryPress::Undo, Some(KeptKind::Removed)) => self.undo_remove(),
            (LibraryPress::Undo, Some(KeptKind::Discarded)) => {
                if let Some(ticket) = press.ticket.as_ref() {
                    self.undo_discard(ticket);
                }
            }
            (LibraryPress::Undo, Some(KeptKind::Heading)) => self.heading_press(false),
            (LibraryPress::Undo, Some(KeptKind::Vital)) => self.undo_vital(),
            (LibraryPress::Undo, Some(KeptKind::Identities)) => {
                let Some(at) = press
                    .ticket
                    .as_ref()
                    .and_then(|ticket| self.kept.identities_at(ticket))
                else {
                    return;
                };
                if !self.kept.identities()[at].key.current(campaigns) || !self.file_undo_ready() {
                    return;
                }
                match self.kept.identities()[at].edits.undo() {
                    Ok(warning) => {
                        self.error = warning.map(PageError::AfterWrite);
                        let repair = self.kept.take_identities(at);
                        self.stale = true;
                        self.content_changed.reload(Some(repair.key.root));
                    }
                    Err(error) => self.error = Some(error.into()),
                }
            }
            (LibraryPress::Undo, Some(KeptKind::Copy)) => {
                let at = press
                    .ticket
                    .as_ref()
                    .and_then(|ticket| self.kept.copy_at(ticket));
                if let Some(at) = at
                    && let Err(error) = self.undo_dependency(at)
                {
                    self.error = Some(error.into());
                }
            }
            (LibraryPress::FixHeading, _) => self.heading_press(true),
            (LibraryPress::UseVital(key, label, value), _) => {
                let (key, label, value) = (*key, *label, *value);
                self.use_vital(key, label, value);
            }
            (LibraryPress::Repair, _) => self.repair(),
            (LibraryPress::EditLine(at, line), _) => {
                if self.open_note.is_some_and(|open| open.note == *at) {
                    self.edit_line(*line);
                }
            }
            (LibraryPress::SeparateEntry(copy), _) => {
                if let Err(error) = self.give_new_identity(copy, campaigns) {
                    self.error = Some(error.into());
                }
            }
            (LibraryPress::SeparateEntries(copies), _) => {
                if let Err(error) = self.separate_entries(copies, campaigns) {
                    self.error = Some(error.into());
                }
            }
            (LibraryPress::CopyDependency(id), _) => {
                let id = *id;
                if let Err(error) = self.copy_dependency_of(id, campaigns) {
                    self.error = Some(error.into());
                }
            }
            (LibraryPress::UpdateLinks, _) => {
                if let Some(ticket) = press.ticket {
                    self.check_links(ticket, ctx);
                }
            }
            _ => self.apply_footer_press(press, campaigns),
        }
    }

    /// Undo remove: the entry comes back with its draft, as the empty reader's footer gives it.
    fn undo_remove(&mut self) {
        if let Some(loaded) = self.loaded.as_mut()
            && let Some(file) = self.kept.removed().map(|gone| Loaded::file_key(&gone.note))
            && let Some(draft) = self.kept.take_discarded(file)
            && let Some(LetGo {
                note, used, chosen, ..
            }) = self.kept.take_removed()
        {
            if used && let (Some(uses), Some(entry)) = (loaded.uses.as_mut(), note.entry.as_ref()) {
                uses.insert(entry.id);
            }
            if chosen
                && let (Some(set), Some(entry)) = (loaded.chosen.as_mut(), note.entry.as_ref())
            {
                set.insert(entry.id);
            }
            let back = loaded.apply(NoteChange::Add(note)).note();
            self.set_open(back);
            let _ = self.draft.replace(draft);
            self.source = true;
            self.disk_change = Some(DiskChange::Missing);
            self.invalidate();
        }
    }

    /// Undo discard: the draft comes back while the editor still holds the saved text.
    fn undo_discard(&mut self, ticket: &Ticket) {
        let Some((loaded, i)) = selection(self.loaded.as_ref(), self.open_note) else {
            return;
        };
        let note = &loaded.notes[i];
        if self.saved_is_draft(note)
            && let Some(text) = self.kept.undo_discard(ticket, note)
        {
            let _ = self.draft.replace(text);
        }
    }

    /// The heading fix (`Use <name>`) or its Undo, on the draft as it is now.
    fn heading_press(&mut self, fix: bool) {
        let Some(note) = self.open_note() else {
            return;
        };
        let editable = note.owner.editable();
        let conflict = self.disk_change.is_some();
        let file: FileId = (note.owner.key(), note.path.clone());
        let current = fix
            .then(|| Entry::parse(&note.path, &self.draft).ok())
            .flatten()
            .filter(|_| editable && !conflict);
        let heading_now = HeadingChoice::new(
            current.as_ref(),
            &self.draft,
            self.kept.heading(),
            &file,
            &self.same_heading,
        );
        let pressed = (
            fix && heading_now.fix.is_some(),
            !fix && self.heading_undo_applies(&file),
        );
        let save = heading_now.apply(pressed, &file, &mut self.draft, &mut self.kept);
        if save {
            self.save_selected(false);
        }
    }

    /// `Use <value>`: the stat fix, computed again from the current text.
    fn use_vital(&mut self, key: &'static str, label: &'static str, value: i64) {
        let Some(note) = self.open_note() else {
            return;
        };
        let file: FileId = (note.owner.key(), note.path.clone());
        let current = Entry::parse(&note.path, &self.draft)
            .ok()
            .filter(|_| note.owner.editable())
            .filter(|entry| {
                creature::vital_checks(entry)
                    .iter()
                    .any(|(at, _, now, _)| *at == key && *now == value)
            });
        if let Some(entry) = current {
            Self::fix_stat(
                (&mut self.kept, &mut self.draft, &mut self.error),
                file,
                &entry,
                (key, label, value),
            );
        }
    }

    /// Undo stat change.
    fn undo_vital(&mut self) {
        let Some(note) = self.open_note() else {
            return;
        };
        let file: FileId = (note.owner.key(), note.path.clone());
        if self.stat_undo_applies(&file)
            && let Some((_, before, _, _)) = self.kept.take_vital()
        {
            let _ = self.draft.replace(before);
        }
    }

    /// Put the caret on the line a warning names, once.
    pub fn edit_line(&mut self, line: usize) {
        if self.disk_change.is_none() && self.open_note().is_some_and(|note| note.owner.editable())
        {
            self.set_source(true);
            self.focus_line = Some(line);
            self.focus_repair = true;
        }
    }

    /// The repair of the open file: a manifest's recovery, or Edit Markdown at the fault.
    pub fn repair(&mut self) {
        match self.recovery() {
            Some((module, path, exists)) => self.write_manifest(module, &path, exists),
            None => {
                self.source = true;
                self.focus_body = false;
                self.focus_repair = true;
            }
        }
    }

    /// The open package manifest's recovery, when it is broken: its package, path and whether
    /// a file is there.
    pub(super) fn recovery(&self) -> Option<(Module, String, bool)> {
        self.open_note()
            .filter(|note| note.is_manifest() && note.error.is_some())
            .and_then(|note| match &note.owner {
                Owner::Package(module) => {
                    let path = note.path.clone();
                    let exists = note.error.as_deref()
                        != Some(crate::content_workspace::DELETED_MANIFEST)
                        && module.path.join(&path).exists();
                    Some((module.clone(), path, exists))
                }
                _ => None,
            })
    }

    /// The copy's Undo (`DependencyUndo`): the link goes back and the copy goes.
    fn undo_dependency(&mut self, at: usize) -> Result<(), String> {
        let Some(DependencyUndo {
            root,
            path,
            made,
            copied_path,
            ..
        }) = self.kept.copies().get(at)
        else {
            return Ok(());
        };
        note_path(root, copied_path)?;
        let unsynced = made.undo_linked(root, path)?;
        self.content_changed.reload(Some(root.clone()));
        self.kept.remove_copy(at);
        self.stale = true;
        self.error = unsynced.map(PageError::AfterWrite);
        Ok(())
    }

    /// `Copy <entry> to <package>`: the campaign entry `id` that the open package entry links to.
    fn copy_dependency_of(&mut self, id: Uuid, campaigns: &Campaigns) -> Result<(), String> {
        let Some((loaded, i)) = selection(self.loaded.as_ref(), self.open_note) else {
            return Ok(());
        };
        let note = &loaded.notes[i];
        if let Some(source) = loaded
            .notes
            .iter()
            .find(|n| n.entry.as_ref().is_some_and(|e| e.id == id))
            && let Some(root) =
                Self::copy_dependency(&mut self.kept, &mut self.error, note, source, campaigns)?
        {
            self.content_changed.reload(Some(root));
            self.stale = true;
        }
        Ok(())
    }

    pub(super) fn open_note(&self) -> Option<&Note> {
        let (loaded, i) = selection(self.loaded.as_ref(), self.open_note)?;
        Some(&loaded.notes[i])
    }

    /// The entry the reader shows, by its file: the open note's, none while a form or Edit
    /// Markdown is in the reader's place.
    pub fn reading(&self) -> Option<Reading> {
        if self.form != Form::Closed || self.source {
            return None;
        }
        let note = self.open_note()?;
        Some(Reading {
            id: note.entry.as_ref()?.id,
            file: (note.owner.key(), note.path.clone()),
        })
    }

    pub(super) fn separation_lock(&self) -> Option<splat_content_ui::file_act::FileUndoLock> {
        let mut lock = splat_content_ui::file_act::FileUndoLock::new(self.undo_lock()?);
        let id = self.open_note()?.entry.as_ref().map(|entry| entry.id);
        lock.add(id, self.open_file()?);
        Some(lock)
    }

    /// Recheck the exact saved note behind an action on the reader.
    pub fn reader_matches_disk(&self) -> bool {
        self.open_note().is_some_and(|note| {
            note.owner
                .root()
                .is_some_and(|root| saved_note_matches(root, &note.path, self.draft.as_str()))
        })
    }

    /// The open entry's file, whole (its owner's folder and its path), or its path for a
    /// built-in entry: as a test names the entry it expects open.
    pub fn open_file(&self) -> Option<std::path::PathBuf> {
        let note = self.open_note()?;
        Some(match note.owner.root() {
            Some(root) => root.join(&note.path),
            None => std::path::PathBuf::from(&note.path),
        })
    }

    // -----------------------------------------------------------------------------------------
    // The reader.

    /// The reader pane's data this frame (`editor_pane` before it draws), or None with no
    /// entry open. `index` is the link index (`reader_link_index`).
    pub fn reader_view(
        &mut self,
        frame: &PaneFrame,
        dialog: Option<&Path>,
        campaigns: &Campaigns,
        index: Option<&Arc<crate::lookup::ContentIndex>>,
        subtitle: &str,
    ) -> Option<(ReaderView, Vec<FooterLine<LibraryPress>>)> {
        let (loaded, i) = selection(self.loaded.as_ref(), self.open_note)?;
        let note = &loaded.notes[i];
        let draft_words = self.draft.shared();
        let recovery = self.recovery();
        let results = self.reader_results(campaigns);
        let draft_lock = self.draft_lock();
        let parsed_draft = self.draft_parse.read(&note.path, &self.draft);
        let parsed: &Result<Entry, String> = &parsed_draft;
        // The reading as the draft's parse read it: the reader below reads the same one.
        let reading = parsed_draft.reading.as_ref();
        // A file with no entry to read is titled by its file name; the file line names its path.
        let file_name = Path::new(&note.path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let title = match &reading {
            Some(reading) => reading.title.clone(),
            None if note.entry.is_none()
                && note.error.as_deref() != Some(crate::content_workspace::DELETED_MANIFEST) =>
            {
                file_name.unwrap_or_else(|| note.name().to_owned())
            }
            None => note.name().to_owned(),
        };
        // A duplicate keeps its folder too: the two readers differ only there.
        let reading_subtitle = reader_subtitle(
            &note.owner,
            &row_line_without_fault(subtitle),
            reading
                .as_ref()
                .and_then(|_| presentation::class_level(parsed.as_ref().ok()?)),
            parsed
                .as_ref()
                .ok()
                .and_then(|entry| entry.fields.get("splat_spell"))
                .and_then(spell_kind),
        );
        let dirty = !self.saved_is_draft(note);
        let editable = note.owner.editable();
        // A file the system will not read has no text to edit: the reader names its fault.
        let fault = note.fault.clone();
        if fault.is_some() {
            self.source = false;
        }
        let conflict = self.disk_change.is_some();
        let duplicate = loaded
            .duplicate_notice(i, draft_lock.clone())
            .map(Notice::into_plain);
        self.just_saved &= !dirty && self.source;
        // The file stopped reading under the draft: its owner line says so, as for a file that
        // never read.
        let stopped_reading = matches!(self.disk_change, Some(DiskChange::Unreadable(_)));
        let about = note.entry.as_ref().is_some_and(|e| e.kind == "package");
        let choices_known = campaigns.active_id().is_some() && loaded.chosen.is_some();
        let mut every_chosen = false;
        // Row 125: a fault on the owner line is typed, from the note's typed state (its file
        // fault, its parse, a deleted manifest), never from its error words. The kind gives the
        // status words and the tone (`outcome::fault_status`), as the row and the message have.
        let owner_fault = match &note.owner {
            Owner::Package(_) if stopped_reading => Some(FaultStatus::CannotRead),
            Owner::Package(_) if about => None,
            Owner::Package(_) if note.manifest_gone => Some(FaultStatus::ManifestDeleted),
            Owner::Package(_) | Owner::Campaign(_)
                if note.error.is_some() || note.fault.is_some() || stopped_reading =>
            {
                Some(FaultStatus::CannotRead)
            }
            _ => None,
        };
        let owner_name = match &note.owner {
            Owner::Package(module) => module.name.clone(),
            _ => "Campaign".to_owned(),
        };
        let package_word = match &note.owner {
            Owner::Package(module) if let Some(fault) = owner_fault => fault.words(&module.name),
            Owner::Package(module) if about && dirty => format!("{} · Package draft", module.name),
            Owner::Package(_) if about && campaigns.active_campaign().is_none() => {
                "No campaign open".into()
            }
            Owner::Package(_) if about && !choices_known => "Campaign choices unknown".into(),
            Owner::Package(module) if about => {
                let count = loaded.index().package_count(module.id);
                every_chosen = loaded.whole.contains(&module.id);
                chosen_count(count.chosen, count.needed, count.total, every_chosen)
            }
            Owner::Package(module) => format!(
                "{} · {}",
                module.name,
                if campaigns.active_id().is_none() {
                    "No campaign open"
                } else if !choices_known {
                    "Campaign choices unknown"
                } else if loaded.chose(note) {
                    "Chosen for this campaign"
                } else if loaded.uses.as_ref().is_some_and(|uses| {
                    note.entry
                        .as_ref()
                        .is_some_and(|entry| uses.contains(&entry.id))
                }) {
                    "Required by this campaign"
                } else {
                    "Not chosen"
                }
            ),
            _ => String::new(),
        };
        // A ready state means Save would accept the draft. Every draft with changes, and every
        // repair draft, asks Save's own check before the write (parse, identity, ownership):
        // the parse is cached, and the identity index is cached until the notes change.
        let refusal = (note.error.is_some() || dirty)
            .then(|| loaded.draft_refusal(i, parsed))
            .flatten();
        // Why Save refuses this draft now. It blocks Save and Ctrl+S, and the state is Invalid.
        let save_refusal = refusal.clone().filter(|_| dirty);
        let (repair_problem, repair_line) =
            draft_repair_problem(note, &self.draft, refusal, recovery.as_ref());
        // A missing link Campaign sent here: the row that holds it in the parsed draft.
        let here = note.owner.root().map(|root| root.join(&note.path));
        let missing_link = self
            .repair_link
            .as_mut()
            .filter(|link| here.as_ref() == Some(&link.path))
            .and_then(|link| {
                // Looked up again only for a new parse, that is, new draft text.
                let line = (*link.found.get_or(parsed_draft.revision(), || {
                    parsed
                        .as_ref()
                        .ok()
                        .and_then(|entry| repair_row(entry, &link.target))
                }))?;
                // The content layer's words; the fault adds the entry, the line and the fix.
                Some((line, link.words.clone()))
            });
        let repair_line = repair_line.or(missing_link.as_ref().map(|(line, _)| *line));
        // A Save that failed on the disk, while this is still the draft it tried to write.
        if let Some(failure) = &self.save_failure {
            #[cfg(any(test, feature = "test-support"))]
            {
                let (checks, reads) = self.failure_checks.get();
                self.failure_checks.set((checks + 1, reads));
            }
            let draft = DraftView::new(
                &self.draft,
                #[cfg(any(test, feature = "test-support"))]
                &self.failure_checks,
            );
            if !failure.owns(note, self.draft.key(), draft) {
                self.save_failure = None;
            }
        }
        let failed = self
            .save_failure
            .as_ref()
            .map(|failure| failure.reason.clone());
        // The save row's state. Its word, Save's weight and why Save waits all come from it
        // (`design::save_row`). A parse fault ends with the draft that parses: the saved file
        // stays unreadable on the owner line until Save, but the draft is not Invalid.
        let mut draft_state = design::DraftState::new(
            design::save_row::DraftOrigin::Saved, // New entry writes the file before it opens
            if dirty {
                design::save_row::Changed::Yes
            } else {
                design::save_row::Changed::No
            },
            design::save_row::Primary::Draft,
        );
        if let Some(refusal) = &save_refusal {
            draft_state = draft_state.check(design::save_row::Diagnosis::refused(refusal.clone()));
        }
        // Lead ruling (s30 B11 F4, R41): a deleted manifest is a missing file, not unreadable
        // text: its warning stays on the owner line and in the footer, and a draft whose text
        // Save accepts says the ready word (`Unsaved`), never `Invalid`. Any other repair
        // problem is unreadable data: `Invalid`, an error. Neither blocks Save (B3's contract).
        let manifest_gone = fault.is_none()
            && note.error.is_some()
            && recovery.as_ref().is_some_and(|(_, _, exists)| !exists);
        if (fault.is_some() || repair_problem.is_some()) && !manifest_gone {
            draft_state = draft_state.check(design::save_row::Diagnosis::unreadable());
        }
        if conflict {
            draft_state = draft_state.changed_on_disk();
        }
        if failed.is_some() {
            // An action-time failure: the disk refused the last Save of this draft.
            draft_state = draft_state.not_saved();
        }
        if self.just_saved {
            draft_state = draft_state.just_saved();
        }
        let can_copy = note
            .entry
            .as_ref()
            .is_some_and(|e| !["package", "campaign", "reference"].contains(&e.kind.as_str()));
        // Every creature shows `Make NPC note`; one that is not the campaign's own says why it
        // waits and what step makes it possible.
        let can_make = note
            .entry
            .as_ref()
            .is_some_and(|e| e.kind == "creature")
            .then(|| match note.owner {
                Owner::Campaign(_) => None,
                _ if campaigns.active_campaign().is_none() => Some(MAKE_NEEDS_CAMPAIGN),
                _ => Some(MAKE_NEEDS_COPY),
            });
        // Round 25 FF3: the campaign choice is a toolbar action, so it never sends the file line's
        // path to a second row: the title keeps one place for chosen and not-chosen entries.
        let about_open_for_choices = self.about_open() && !dirty;
        let choose = match &note.owner {
            Owner::Package(_)
                if about && about_open_for_choices && choices_known && !every_chosen =>
            {
                Some("Use whole package now")
            }
            Owner::Package(_)
                if !about
                    && choices_known
                    && note.entry.is_some()
                    && !loaded.in_scope(note, Scope::Uses) =>
            {
                Some("Choose for this campaign")
            }
            _ => None,
        };
        let owner_name = owner_name.as_str();
        let d = colors().document;
        // The toolbar (`ReaderToolbar::show`).
        let blocks = self.draft_blocks();
        let on_disk = draft_state.file_changed();
        let held = draft_state.discard_shown() || on_disk;
        let draft_reason = held.then_some(if on_disk {
            design::save_row::CHANGED_ON_DISK
        } else {
            blocks.long()
        });
        let copy_waits = Places::of(campaigns).copy();
        let mut actions: Vec<(&'static str, ReaderAct, Option<String>)> = Vec::new();
        // Another page finds an entry by its id: World, Encounters and Lookup. A second file with
        // the same id (a sync conflict) makes each action that sends it there wait until the two
        // are separate entries, so no page opens the other file.
        let one_file = duplicate.is_some().then_some(OPEN_NEEDS_ONE_FILE);
        // A World note or an encounter of the open campaign has its own page, made for it: the
        // first action opens it there.
        if let (Owner::Campaign(owner), Some(entry)) = (&note.owner, &note.entry)
            && campaigns.active_id() == Some(owner.id)
        {
            let open_reason = one_file.or(draft_reason).map(str::to_owned);
            match entry.kind.as_str() {
                "world" => actions.push(("Open in World", ReaderAct::OpenWorld, open_reason)),
                "encounter" => {
                    actions.push(("Open in Encounters", ReaderAct::OpenEncounter, open_reason))
                }
                _ => {}
            }
        }
        if can_copy {
            let reason = copy_waits
                .as_ref()
                .map(|reason| reason.as_str())
                .or(draft_reason)
                .map(str::to_owned);
            actions.push(("Copy to…", ReaderAct::Copy, reason));
        }
        if let Some(waits) = can_make {
            actions.push((
                "Make NPC note",
                ReaderAct::Make,
                waits.or(draft_reason).map(str::to_owned),
            ));
        }
        if let Some(label) = choose {
            actions.push((label, ReaderAct::Choose, draft_reason.map(str::to_owned)));
        }
        // Open in Lookup: the creature stays in Lookup while the DM opens another one here.
        let usable_creature = if note
            .entry
            .as_ref()
            .is_some_and(|entry| entry.kind == "creature")
        {
            let usable = campaigns.active_id().is_none() || loaded.in_scope(note, Scope::Uses);
            // Reading the saved file needs no campaign choice. Playing it still does.
            let reason = one_file;
            actions.push((
                "Open in Lookup",
                ReaderAct::Compare,
                reason.map(str::to_owned),
            ));
            if campaigns.active_id().is_none() {
                actions.sort_by_key(|(_, _, reason)| reason.is_some());
            }
            usable && reason.is_none()
        } else {
            false
        };
        // Delete entry, last: an entry the campaign owns. Its result has Undo.
        if Self::deletable_version(note).is_some() {
            actions.push((
                "Delete entry",
                ReaderAct::Delete,
                draft_reason.map(str::to_owned),
            ));
        }
        let save_row = editable && (self.source || dirty) && !conflict;
        let toolbar = Toolbar {
            usable_creature,
            source: self.source,
            source_label: if editable { "Edit Markdown" } else { "Source" },
            mode_blocked: fault.as_ref().map(|_| UNREAD_EDIT.as_str().to_owned()),
            actions,
        };
        let save_row = save_row.then(|| SaveRowView {
            word: draft_state.word(),
            discard: draft_state.discard_shown(),
            problem: repair_problem
                .as_ref()
                .map(|problem| fault_line(&LibraryFault::Repair(problem, Tone::Error)).1),
            save_blocked: draft_state.save_blocked().map(str::to_owned),
            primary: draft_state.save_weight() == design::save_row::SaveWeight::Primary,
        });
        // The owner and file line.
        let read_only = self
            .save_failure
            .as_ref()
            .is_some_and(|failure| failure.read_only.is_some())
            && note.error.is_none()
            && !stopped_reading;
        let status = match &note.owner {
            Owner::Builtin => (
                icons::READ_ONLY,
                "Built-in · Read only".to_owned(),
                d.read_only,
            ),
            _ if let Some(fault) = owner_fault => {
                let (icon, color) = tone_parts(fault.severity().tone());
                let mut words = fault.words(owner_name);
                if note.error.is_some() && dirty && !manifest_gone && !stopped_reading {
                    words.push_str(" on disk");
                    if repair_problem.is_none() && failed.is_none() && !conflict {
                        words.push_str(" · Correction ready");
                    }
                }
                (icon, words, color)
            }
            Owner::Package(module) if read_only => (
                icons::READ_ONLY,
                format!("{} · Read only", module.name),
                d.read_only,
            ),
            Owner::Package(_) => (icons::EDIT, package_word.clone(), d.clean),
            _ if read_only => (
                icons::READ_ONLY,
                "Campaign · Read only".to_owned(),
                d.read_only,
            ),
            _ => (icons::EDIT, "Campaign · Editable".to_owned(), d.clean),
        };
        let unread = fault.is_some() || stopped_reading;
        let moved_path = self
            .disk_change
            .as_ref()
            .and_then(DiskChange::moved_to)
            .map(str::to_owned);
        let file_gone_now = matches!(self.disk_change, Some(DiskChange::Missing));
        let deleted_manifest = recovery.as_ref().is_some_and(|(_, _, exists)| !exists);
        let file_line = FileLine {
            status,
            file: note.owner.root().map(|root| {
                (
                    root.to_path_buf(),
                    moved_path.clone().unwrap_or_else(|| note.path.clone()),
                )
            }),
            moved_from: moved_path.as_ref().map(|_| {
                format!(
                    "moved from {}/",
                    Path::new(&note.path)
                        .parent()
                        .unwrap_or(Path::new(""))
                        .display()
                )
            }),
            obsidian: note
                .owner
                .root()
                .is_some_and(|root| obsidian_for(root, &note.owner))
                && !unread,
            folder_only: deleted_manifest || file_gone_now,
        };
        // The body's subtitle (`editor_pane`'s reader measure).
        let kind_line = reader_kind_line(&note.owner, &reading_subtitle);
        let kind_line = kind_line.strip_suffix(" · Campaign").unwrap_or(&kind_line);
        let body_subtitle = if note.error.is_some() {
            match note.unreadable_kind() {
                Section::Unreadable | Section::Other => "",
                Section::PackageDetails => "Package",
                kind => kind.label().trim_end_matches('s'),
            }
            .to_owned()
        } else if kind_line == "Campaign" {
            note.section().label().trim_end_matches('s').to_owned()
        } else {
            kind_line.to_owned()
        };
        let mut notices = Vec::new();
        if let Some(fault) = &fault {
            let (tone, words) = fault_line(&LibraryFault::Unread(fault, false));
            notices.push(BodyNotice {
                tone,
                words,
                repair: Some(("Try again".to_owned(), None, None)),
                details: Some(fault.system.clone()),
            });
        }
        if let Some(problem) = &repair_problem {
            let lock = draft_lock.as_ref().map(|lock| lock.as_str().to_owned());
            let (tone, words) = match &recovery {
                Some((_, _, exists)) => fault_line(&LibraryFault::Repair(
                    problem,
                    crate::content_workspace::manifest_fault_tone(*exists),
                )),
                None => fault_line(&LibraryFault::Repair(problem, Tone::Error)),
            };
            let repair = match &recovery {
                Some((_, path, true)) => Some((
                    format!("Replace with a basic {path}"),
                    lock,
                    Some(manifest_replace_help(path).as_str().to_owned()),
                )),
                Some((_, _, false)) => Some(("Write the manifest again".to_owned(), lock, None)),
                None if self.source => None,
                None => Some(("Fix in editor".to_owned(), None, None)),
            };
            notices.push(BodyNotice {
                tone,
                words,
                repair,
                details: None,
            });
        }
        // The disk change's placeholder.
        let disk = self.disk_change.as_ref().map(|change| {
            let sentence;
            let fault = match change {
                DiskChange::Unreadable(error) => LibraryFault::Unread(error, true),
                DiskChange::Moved { path, .. } => {
                    sentence = crate::sentence!(
                        "This entry moved on disk. Saving your draft replaces the text in {}.",
                        path
                    );
                    LibraryFault::Warning(&sentence)
                }
                DiskChange::Changed(_) => {
                    sentence = changed_on_disk(note.entry.as_ref().map_or("", |entry| &entry.name));
                    LibraryFault::Warning(&sentence)
                }
                DiskChange::Missing => {
                    let names = loaded.dependents(note);
                    sentence = if names.is_empty() {
                        DELETED_ON_DISK
                    } else {
                        DELETED_ON_DISK
                            .then(crate::sentence!("{} needs this entry.", name_list(&names)))
                    };
                    LibraryFault::Warning(&sentence)
                }
            };
            let (tone, words) = fault_line(&fault);
            DiskView {
                tone,
                words,
                file: (note.owner.key(), note.path.clone()),
                change: change.clone(),
            }
        });
        // The footer (`editor_pane`'s typed footer, built the same way).
        let heading = HeadingChoice::new(
            (editable && !conflict)
                .then(|| parsed.as_ref().ok())
                .flatten(),
            &self.draft,
            self.kept.heading(),
            &(note.owner.key(), note.path.clone()),
            &self.same_heading,
        );
        let choices_in_reader = !self.source && !conflict;
        let dependencies: Vec<(Uuid, Sentence, (String, String))> = match (&note.owner, &note.entry)
        {
            (Owner::Package(package), Some(entry)) if choices_in_reader => index
                .map(|index| {
                    index
                        .campaign_dependencies(entry)
                        .into_iter()
                        .map(|at| {
                            let dependency = &index.items[at].entry;
                            (
                                dependency.id,
                                crate::sentence!(
                                    "{} links to {}, which is in this campaign only. Another campaign that uses {} will not find it.",
                                    entry.name,
                                    dependency.name,
                                    package.name
                                ),
                                (dependency.name.clone(), package.name.clone()),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let edit = editable && (self.source || dirty) && !conflict;
        let vital_result = edit
            .then(|| self.stat_result_for(&(note.owner.key(), note.path.clone())))
            .flatten();
        let vitals = match (edit, parsed) {
            (true, Ok(entry)) => creature::vital_checks(entry),
            _ => Vec::new(),
        };
        let broken: Vec<(usize, Sentence)> = match (edit, index, parsed) {
            (true, Some(index), Ok(entry)) if note.owner.editable() && !note.is_manifest() => {
                let skip = missing_link.as_ref().map(|(at, _)| *at);
                let fresh = self
                    .broken_lines
                    .as_ref()
                    .is_some_and(|(seen, known, at, _)| {
                        *seen == parsed_draft.revision()
                            && *known == index.generation()
                            && *at == skip
                    });
                if !fresh {
                    let warnings = broken_link_warnings(&self.draft, entry, index, skip);
                    self.broken_lines =
                        Some((parsed_draft.revision(), index.generation(), skip, warnings));
                }
                self.broken_lines
                    .as_ref()
                    .map(|(_, _, _, warnings)| warnings.clone())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        if dirty {
            self.kept.take_discarded(Loaded::file_key(note));
        }
        let mut messages = Messages::new();
        let undo = |step: UndoStep| step.pressed_as(LibraryPress::Undo);
        let discarded = if self.kept.discarded(note).is_some() {
            self.kept
                .outcome_for(
                    frame,
                    &kept::KeptOwner::Discarded(Loaded::file_key(note)),
                    || {
                        Some(KeptOutcome::Notice(
                            Notice::new(crate::design::outcome::discarded_draft(note.name())),
                            undo(UndoStep::of(Verb::Discard, note.name())),
                        ))
                    },
                )
                .map(|line| line.into_plain())
        } else {
            None
        };
        if let Some(words) = &heading.undo
            && let Some(line) = self.kept.outcome(frame, KeptKind::Heading, || {
                Some(
                    Said::new(words.clone())
                        .undo(undo(HEADING_CHANGE_UNDO))
                        .into(),
                )
            })
        {
            messages.kept(line);
        }
        if let Some(words) = vital_result
            && let Some(line) = self.kept.outcome(frame, KeptKind::Vital, || {
                Some(Said::new(words).undo(undo(STAT_CHANGE_UNDO)).into())
            })
        {
            messages.kept(line);
        }
        if choices_in_reader && let Some(root) = note.owner.root() {
            for line in self.kept.copy_lines(frame, root, &note.path, |copy| {
                Said::new(crate::sentence!(
                    "{} copied to {} and linked.",
                    copy.name,
                    copy.package
                ))
                .undo(undo(UndoStep::of(Verb::Copy, copy.name.as_str())))
                .into()
            }) {
                messages.kept(line);
            }
        }
        self.page_messages(frame, &mut messages, &results, campaigns, dialog);
        // During a repair, the current line belongs with Save and the editor's caret.
        // A manifest's recovery choices stay together with their message in the footer.
        if edit {
            let repair = recovery.as_ref().filter(|_| note.error.is_some());
            let reason_tone = recovery
                .as_ref()
                .filter(|_| note.error.is_some())
                .map_or(Tone::Error, |(_, _, exists)| {
                    crate::content_workspace::manifest_fault_tone(*exists)
                });
            let problem = repair_problem
                .as_deref()
                .or(repair.and(note.error.as_deref()));
            if let Some(problem) = problem.filter(|_| !self.source || repair.is_some()) {
                let fault = FaultMessage::new(&LibraryFault::Repair(problem, reason_tone));
                messages.outcome(match repair {
                    Some((_, path, exists)) => {
                        fault.choice(recovery_choice(path, *exists, draft_lock.clone()))
                    }
                    None => fault,
                });
            }
            if let Some(failure) = &failed {
                messages.outcome(FaultMessage::new(&LibraryFault::NotSaved(failure)));
            }
            let fix = |line| {
                Choice::named(
                    crate::choice!("Go to line {}", line),
                    LibraryPress::EditLine(loaded.note_at(i), line),
                )
            };
            if let Some((line, words)) = &missing_link {
                messages.outcome(
                    FaultMessage::new(&LibraryFault::Link { line: *line, words })
                        .choice(fix(*line)),
                );
            }
            for (line, words) in &broken {
                messages.outcome(Notice::warning(words.clone()).choice(fix(*line)));
            }
            for (key, label, value, words) in &vitals {
                messages.outcome(Notice::warning(words.clone()).choice(Choice::named(
                    crate::choice!("Use {}", value),
                    LibraryPress::UseVital(key, label, *value),
                )));
            }
        }
        if let Some((words, name, _)) = &heading.fix {
            messages.outcome(Notice::warning(words.clone()).choice(Choice::named(
                crate::choice!("Use {}", name),
                LibraryPress::FixHeading,
            )));
        }
        for (id, words, (name, package)) in &dependencies {
            let choice = Choice::named(
                crate::choice!("Copy {} to {}", name, package),
                LibraryPress::CopyDependency(*id),
            );
            messages.outcome(
                Notice::warning(words.clone()).choice(match draft_lock.clone() {
                    Some(reason) => choice.blocked(reason),
                    None => choice,
                }),
            );
        }
        page_faults(&mut messages, &[self.error.as_ref()]);
        let footer = messages.into_plain();
        let link_choices = self.link_choices.clone();
        Some((
            ReaderView {
                note: i,
                key: (note.owner.key(), note.path.clone()),
                title,
                subtitle: body_subtitle,
                toolbar,
                file_line,
                save_row,
                discarded,
                duplicate,
                editable,
                notices,
                disk,
                draft: draft_words,
                link_choices,
                parsed: parsed_draft,
                name: note.name().to_owned(),
                origin: ReaderOrigin {
                    path: note.path.clone(),
                    owner: note.owner.label(),
                    builtin: note.owner == Owner::Builtin,
                },
                repair_line,
            },
            footer,
        ))
    }

    /// The subtitle line the reader starts from: the open note's list line.
    pub fn open_subtitle(&self) -> String {
        selection(self.loaded.as_ref(), self.open_note)
            .and_then(|(loaded, i)| loaded.subtitles().get(i).cloned())
            .unwrap_or_default()
    }

    // -----------------------------------------------------------------------------------------
    // The reader's acts.

    /// The mode switch: Read or Edit Markdown.
    pub fn set_source(&mut self, source: bool) {
        if self.source == source {
            return;
        }
        let note = self.open_note();
        let error = note.is_some_and(|note| note.error.is_some());
        let fault = note.is_some_and(|note| note.fault.is_some());
        if fault {
            return;
        }
        self.use_reader();
        self.dismiss_links();
        self.source = source;
        let _ = self.kept.take_scope_notice();
        self.focus_repair = self.source && error;
        self.focus_body = self.source;
    }

    /// The draft's new words, from the editor.
    pub fn edit_draft(&mut self, words: &str) {
        if self.draft.as_str() == words {
            return;
        }
        let _ = self.draft.replace(words);
        if let Some(note) = self.open_note()
            && !self.saved_is_draft(note)
        {
            let file = Loaded::file_key(note);
            self.kept.take_discarded(file);
        }
    }

    /// Save, or Ctrl+S: only when the save row would save.
    pub fn save(&mut self, campaigns: &Campaigns) {
        if self.save_allowed(campaigns) {
            self.save_selected(false);
        }
    }

    /// Whether Save would run now (`DraftState::can_save` for the open draft).
    pub fn save_allowed(&mut self, campaigns: &Campaigns) -> bool {
        if self.form != Form::Closed || self.loading() || self.empty_scope() {
            return false;
        }
        let Some((loaded, i)) = selection(self.loaded.as_ref(), self.open_note) else {
            return false;
        };
        let note = &loaded.notes[i];
        if !note.owner.editable() || self.disk_change.is_some() {
            return false;
        }
        let _ = campaigns;
        let dirty = !self.saved_is_draft(note);
        if !dirty {
            return false;
        }
        let parsed = self.draft_parse.read(&note.path, &self.draft);
        loaded.draft_refusal(i, &parsed).is_none() || note.error.is_some()
    }

    /// Discard: the saved text comes back, with an Undo.
    pub fn discard(&mut self) {
        let Some((loaded, i)) = selection(self.loaded.as_ref(), self.open_note) else {
            return;
        };
        let note = &loaded.notes[i];
        Self::discard_draft((&mut self.kept, &mut self.draft, &mut self.error), note);
    }

    /// A toolbar belongs to the open file and the entry in it. Either can
    /// change independently when a sync lands. A form replaces the toolbar.
    pub fn toolbar_owner(&self) -> Option<ToolbarOwner> {
        if self.form != Form::Closed {
            return None;
        }
        let note = self.open_note()?;
        Some(ToolbarOwner(
            (note.owner.key(), note.path.clone()),
            note.entry.as_ref().map(|e| e.id),
        ))
    }

    /// A queued press can outlive its file or a change in what a draft allows.
    pub fn reader_act(
        &mut self,
        owner: &ToolbarOwner,
        label: &str,
        act: ReaderAct,
        campaigns: &Campaigns,
        index: Option<&Arc<crate::lookup::ContentIndex>>,
    ) {
        if self.toolbar_owner().as_ref() != Some(owner) {
            return;
        }
        let Some((view, _)) = self.reader_view(
            &PaneFrame::footer(false),
            None,
            campaigns,
            index,
            &self.open_subtitle(),
        ) else {
            return;
        };
        if !view
            .toolbar
            .actions
            .iter()
            .any(|&(name, action, ref reason)| name == label && action == act && reason.is_none())
        {
            return;
        }
        let Some(note) = self.open_note() else {
            return;
        };
        match act {
            ReaderAct::Copy => {
                self.copy = note
                    .entry
                    .as_ref()
                    .map(|entry| crate::content_workspace::CopySource {
                        entry: entry.clone(),
                        text: note.text.to_string(),
                        root: note.owner.root().map(Path::to_path_buf),
                        campaign: match &note.owner {
                            Owner::Campaign(campaign) => Some(campaign.clone()),
                            _ => None,
                        },
                    });
            }
            ReaderAct::Make => {
                if let (Owner::Campaign(campaign), Some(entry)) = (&note.owner, &note.entry) {
                    let campaign = campaign.clone();
                    match crate::world::make_npc_note(&campaign, entry) {
                        Ok(made) => {
                            self.stale = true;
                            self.content_changed.reload(Some(campaign.path.clone()));
                            self.open_world_npc = Some((campaign, made));
                        }
                        Err(error) => self.error = Some(error.into()),
                    }
                }
            }
            ReaderAct::OpenWorld | ReaderAct::OpenEncounter => {
                if let Some(entry) = &note.entry {
                    self.open_elsewhere = Some(match act {
                        ReaderAct::OpenWorld => OpenElsewhere::World(entry.id),
                        _ => OpenElsewhere::Encounter(entry.id),
                    });
                }
            }
            ReaderAct::Delete => self.delete_entry(),
            ReaderAct::Compare => {
                if let Some(index) = self.selected() {
                    self.peek_file(index);
                }
            }
            ReaderAct::Choose => {
                if let Owner::Package(module) = &note.owner {
                    if note.entry.as_ref().is_some_and(|e| e.kind == "package") {
                        let module = module.clone();
                        self.choose_all(&module, campaigns);
                    } else if let Some(entry) = &note.entry {
                        let (module, entry) = (module.clone(), entry.clone());
                        self.choose_entry(&module, &entry, campaigns);
                    }
                }
            }
        }
    }

    /// A press on a previous file or a superseded conflict does nothing.
    pub fn choose_disk(
        &mut self,
        shown: &DiskView,
        choice: design::DraftChoice,
        ctx: &StateContext,
        campaigns: &Campaigns,
    ) {
        if self.disk_change.as_ref() != Some(&shown.change)
            || !self
                .open_note()
                .is_some_and(|note| note.owner.key() == shown.file.0 && note.path == shown.file.1)
        {
            return;
        }
        match choice {
            design::DraftChoice::Keep if matches!(shown.change, DiskChange::Unreadable(_)) => {
                self.read_again(ctx, campaigns)
            }
            design::DraftChoice::Keep => self.overwrite_with_draft(),
            design::DraftChoice::Discard => self.lose_draft(),
        }
    }

    fn overwrite_with_draft(&mut self) {
        let Some((loaded, i)) = selection(self.loaded.as_mut(), self.open_note) else {
            return;
        };
        let Some(change) = self.disk_change.take() else {
            return;
        };
        let file_gone = matches!(change, DiskChange::Missing);
        self.stale |= matches!(change, DiskChange::Moved { .. });
        loaded.edit(i, |note| {
            let text = match change {
                DiskChange::Moved { path, text } => {
                    note.path = path;
                    text
                }
                DiskChange::Changed(text) => text,
                DiskChange::Missing | DiskChange::Unreadable(_) => return,
            };
            note.text = crate::design::memo::Revised::new(text.into());
        });
        self.save_selected(file_gone);
    }

    /// The disk change's red choice: the file wins and the draft goes, with an Undo.
    pub fn lose_draft(&mut self) {
        if let Some(i) = self.selected() {
            self.reload_note_from_disk(i);
        }
    }

    /// Try again: the open file is read again.
    pub fn read_again(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        if let Some(root) = self
            .open_note()
            .and_then(|note| note.owner.root().map(Path::to_path_buf))
        {
            self.refresh_destination(&root, ctx, campaigns);
        }
    }

    pub fn missing_event(&mut self) {
        self.error = Some(PageError::Own(crate::sentence!(
            "This event is no longer on the Timeline."
        )));
    }

    pub fn dismiss_links(&mut self) -> bool {
        self.link_choices.take().is_some()
    }

    /// Resolve once per press. A bare ID shared by two files is not a
    /// choice between names. Keep the exact paths of actual name matches.
    pub fn offer_links(&mut self, target: &str, index: &crate::lookup::ContentIndex) {
        use content::links::{Leads, leads_to};
        let Some(source) = self.reading() else { return };
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        let (Leads::Many(found), link) = leads_to(index, target) else {
            return;
        };
        // Group duplicate claims before consulting the ID index. A sync
        // copy must neither multiply the choices nor bypass the ID guard.
        let mut paths = std::collections::HashMap::new();
        let mut ids = Vec::new();
        for position in found {
            let entry = &index.items[position].entry;
            paths
                .entry(entry.id)
                .or_insert_with(|| {
                    ids.push(entry.id);
                    std::collections::HashSet::new()
                })
                .insert(entry.path.as_str());
        }
        if ids.len() < 2 {
            return;
        }
        let mut files = Vec::new();
        for id in ids {
            for &at in loaded.entries_with_id(id) {
                let note = &loaded.notes[at];
                if paths[&id].contains(note.path.as_str()) {
                    let path = note.owner.root().unwrap_or(Path::new("")).join(&note.path);
                    files.push((
                        at,
                        format!("{} · {}", note.name(), note.owner.label()),
                        path,
                    ));
                }
            }
        }
        if files.len() > 1 {
            let labels = crate::campaigns::folder_labels(
                files
                    .iter()
                    .map(|(_, name, path)| (name.as_str(), path.as_path())),
            );
            self.link_choices = Some(Arc::new(LinkChoices {
                opening: design::memo::Revised::new(()).revision(),
                source,
                heading: link
                    .heading
                    .map(|h| h.rsplit('#').next().unwrap_or(h).to_owned()),
                rows: files
                    .iter()
                    .zip(labels)
                    .filter_map(|((at, ..), label)| {
                        let note = &loaded.notes[*at];
                        Some((
                            *at,
                            label,
                            Reading {
                                id: note.entry.as_ref()?.id,
                                file: Loaded::file_key(note),
                            },
                        ))
                    })
                    .collect(),
            }));
        }
    }

    pub fn choose_link(
        &mut self,
        shown: &LinkChoices,
        at: usize,
    ) -> Option<(Uuid, Option<String>)> {
        if !self
            .link_choices
            .as_ref()
            .is_some_and(|current| current.opening == shown.opening)
            || self.reading().as_ref() != Some(&shown.source)
        {
            return None;
        }
        let (_, _, target) = shown.rows.iter().find(|(row, ..)| *row == at)?;
        let note = self.loaded.as_ref()?.notes.get(at)?;
        if note.entry.as_ref()?.id != target.id || Loaded::file_key(note) != target.file {
            return None;
        }
        self.open_link(at)
            .then(|| (target.id, shown.heading.clone()))
    }

    /// Where a note link in the open note goes, for its press and its card: the
    /// link index's destination, where an object whose id and path two loaded files have is
    /// those files, which the link cannot choose between. The open note's own file is no such
    /// choice: the link is in it (`in_open_file`).
    pub fn note_destination(
        &self,
        target: &str,
        index: &crate::lookup::ContentIndex,
    ) -> crate::lookup::card::Destination {
        use crate::lookup::card::Destination;
        let from = self
            .open_note()
            .and_then(|note| note.entry.as_ref().map(crate::lookup::NoteFile::of));
        let to = index.note_link(target, from.as_ref());
        let files = match (&to, self.loaded.as_ref()) {
            _ if self.in_open_file(&to) => 0,
            (Destination::Object { id, path, .. }, Some(loaded)) => loaded.files_of(*id, path),
            _ => 0,
        };
        match to {
            Destination::Object { id, path, heading } if files > 1 => Destination::Several {
                heading,
                files: vec![crate::lookup::NoteFile::new(id, &path); files],
                words: target.to_owned(),
            },
            to => to,
        }
    }

    /// Whether `to` is the open note's own file, by its id and path: where a link to a heading
    /// of its own note (`[[#Ford]]`) goes, as the link resolver finds it in the file the link is
    /// in.
    pub fn in_open_file(&self, to: &crate::lookup::card::Destination) -> bool {
        let open = self.open_note().and_then(|note| note.entry.as_ref());
        matches!((to, open), (crate::lookup::card::Destination::Object { id, path, .. }, Some(entry))
            if *id == entry.id && *path == entry.path)
    }

    /// The one way a link opens a Library entry (an entry link, a wiki link, a link's choice):
    /// the entry `id` in the file `path`, of `owner` when the link knows it (`Links::owner`;
    /// two packages can hold one path and one id), found in the notes loaded now (a reload moves
    /// places). One such file opens (`open_link`). Two or more that nothing tells apart open
    /// nothing, and the current entry stays. An id no loaded file has is not the Library's: it
    /// opens in Lookup (`peek`). True when an entry opened.
    pub fn open_link_to(&mut self, id: uuid::Uuid, path: &str, owner: Option<&str>) -> bool {
        let Some(loaded) = self.loaded.as_ref() else {
            return false;
        };
        let files = loaded.entries_with_id(id);
        let mut matching = files.iter().copied().filter(|&at| {
            let note = &loaded.notes[at];
            note.entry.as_ref().is_some_and(|entry| entry.path == path)
                && owner.is_none_or(|owner| format!("{:?}", note.owner.key()) == owner)
        });
        match (matching.next(), matching.next()) {
            (Some(at), None) => self.open_link(at),
            (None, _) if files.is_empty() => {
                self.peek = Some(Peek::Link(id));
                true
            }
            _ => false,
        }
    }

    /// One of a link's choices, or a link that found one entry. Lookup receives the exact file beside a draft.
    pub fn open_link(&mut self, index: usize) -> bool {
        self.dismiss_links();
        if self.dirty() {
            self.peek_file(index);
            self.peek.is_some()
        } else {
            self.open_entry(index);
            true
        }
    }

    /// The draft's title for the reader's tests.
    pub fn open_name(&self) -> Option<&str> {
        self.open_note().map(Note::name)
    }

    /// The open note's path in its owner's folder, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_path(&self) -> Option<&str> {
        self.open_note().map(|note| note.path.as_str())
    }
}

// ---------------------------------------------------------------------------------------------
// The forms.

/// The cancel button owns the draft that supplied its words. A delayed
/// press must not discard a replacement draft or one from another campaign.
pub struct DismissEntry {
    campaign: Option<Uuid>,
    draft: NewEntry,
}

impl DismissEntry {
    pub fn label(&self) -> String {
        if !self.draft.changed() {
            "Cancel".to_owned()
        } else if self.draft.name.trim().is_empty() {
            "Discard new entry".to_owned()
        } else {
            format!("Discard “{}”", self.draft.name.trim())
        }
    }
}

/// The New entry form this frame.
pub struct NewEntryView {
    pub dismiss: DismissEntry,
    pub name: String,
    pub kind: String,
    pub kinds: Vec<(String, String)>,
    pub places: Vec<(OwnerKey, String)>,
    pub place: Option<OwnerKey>,
    pub folder: String,
    /// The `Adds this entry to the campaign’s package choices` box, when it shows: ticked.
    pub use_box: Option<bool>,
    pub whole: bool,
    /// The reason Create waits or the file it will write.
    pub creation: design::layout::Creation<(PathBuf, String, String)>,
    /// Folder suggestions for the folder field.
    pub root: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum PackageFocus {
    Folder,
    Name,
}

/// Manage packages this frame.
pub struct PackageFormView {
    pub path: String,
    pub add_blocked: Option<String>,
    pub browse_blocked: Option<String>,
    /// A copied folder: its warning words, whether the name form is open, and its id.
    pub copy: Option<CopyView>,
    pub name: String,
    pub folder: String,
    pub creation: design::layout::Creation<String>,
    pub discard: bool,
    pub chosen: Option<bool>,
    pub registered: Vec<(Module, String)>,
    pub unregister_blocked: Option<String>,
}

/// A copied package folder, in Manage packages.
pub struct CopyView {
    pub warning: String,
    pub naming: bool,
    pub id: String,
    pub repair_blocked: Option<String>,
    pub name: String,
    pub chosen: Option<bool>,
    pub help: &'static str,
    pub register_blocked: Option<String>,
}

/// Count the affected entries at the same press that checks their users.
pub(super) struct UnregisterReason {
    label: String,
    count: usize,
    words: String,
}

/// The unregister confirmation.
pub struct UnregisterView {
    pub question: design::removal::Question,
    pub title: String,
    pub words: String,
    pub reason: String,
    pub folder: String,
}

impl Library {
    /// Resolve the stored key against the current registrations, including on
    /// submit. A missing destination never falls back to the next package.
    pub(super) fn new_place_now(&self, campaigns: &Campaigns) -> Option<Owner> {
        let campaign = campaigns.active_campaign();
        let packages = campaigns.modules();
        let package = |id| {
            packages
                .iter()
                .find(|m| m.id == id)
                .cloned()
                .map(Owner::Package)
        };
        match self.new_entry.destination {
            Some(OwnerKey::Campaign(id)) => campaign.filter(|c| c.id == id).map(Owner::Campaign),
            Some(OwnerKey::Package(id)) => package(id),
            Some(OwnerKey::Builtin) => None,
            None => {
                if let Scope::Package(id) = self.scope
                    && let Some(owner) = package(id)
                {
                    return Some(owner);
                }
                campaign
                    .map(Owner::Campaign)
                    .or_else(|| packages.first().cloned().map(Owner::Package))
            }
        }
    }

    /// The editor and the New entry form can each hold a separate draft.
    pub fn edit_blocker(&self) -> Option<String> {
        self.dirty().then(|| {
            format!(
                "Save or discard “{}” first.",
                self.open_name().unwrap_or("Library draft")
            )
        })
    }

    pub fn discard_new_entry(&mut self, shown: &DismissEntry, campaigns: &Campaigns) {
        if self.form != Form::Entry
            || shown.campaign != campaigns.active_id()
            || shown.draft != self.new_entry
        {
            return;
        }
        if self.entry_draft() {
            self.kept
                .set_new_draft((campaigns.active_id(), std::mem::take(&mut self.new_entry)));
        }
        self.finish_new_entry();
    }

    /// The New entry form, or None when it has nothing to offer.
    pub fn new_entry_view(&mut self, campaigns: &Campaigns) -> Option<NewEntryView> {
        self.ensure_new_kind();
        self.loaded.as_ref()?;
        let destinations: Vec<_> = campaigns
            .active_campaign()
            .into_iter()
            .map(|campaign| (OwnerKey::Campaign(campaign.id), "Campaign".to_owned()))
            .chain(campaigns.labeled_packages().map(|(package, label)| {
                (OwnerKey::Package(package.id), format!("Package · {label}"))
            }))
            .collect();
        if destinations.is_empty() && !self.new_entry.changed() {
            return None;
        }
        let current = self.new_place_now(campaigns);
        let owner = current.as_ref();
        let kinds = presentation::NEW_KINDS
            .iter()
            .map(|(kind, word, _)| ((*kind).to_owned(), (*word).to_owned()))
            .collect();
        let whole = owner.is_some_and(|owner| self.whole_package(owner));
        let blocked = if self.dirty() {
            Some("Return to the open editor first.")
        } else if owner.is_none() {
            Some("Choose a destination first.")
        } else if self.new_entry.name.trim().is_empty() {
            Some("Type a name first.")
        } else {
            owner.and_then(|owner| self.new_choice_block(owner, campaigns))
        };
        let relative = self.new_relative();
        let root = owner.and_then(Owner::root).map(Path::to_owned);
        Some(NewEntryView {
            dismiss: DismissEntry {
                campaign: campaigns.active_id(),
                draft: self.new_entry.clone(),
            },
            name: self.new_entry.name.clone(),
            kind: self.new_entry.kind.clone(),
            kinds,
            places: destinations,
            place: owner.map(Owner::key),
            folder: self.new_entry.folder.clone(),
            whole,
            use_box: (!whole
                && matches!(owner, Some(Owner::Package(_)))
                && campaigns.active_campaign().is_some())
            .then_some(!self.new_entry.not_used),
            creation: design::layout::Creation::new(blocked, || {
                owner.zip(root.clone()).map(|(owner, root)| {
                    let destination = match owner {
                        Owner::Package(package) => package.name.clone(),
                        Owner::Campaign(campaign) => campaign.name.clone(),
                        Owner::Builtin => BUILTIN_NAME.to_owned(),
                    };
                    (root, relative, destination)
                })
            }),
            root,
        })
    }

    pub(super) fn whole_package(&self, owner: &Owner) -> bool {
        matches!(owner, Owner::Package(module) if self.loaded.as_ref()
            .is_some_and(|loaded| loaded.whole.contains(&module.id)))
    }

    fn new_choice_block(&self, owner: &Owner, campaigns: &Campaigns) -> Option<&'static str> {
        self.loaded
            .as_ref()?
            .whole
            .blocked(owner.key(), !self.new_entry.not_used, campaigns)
    }

    fn new_relative(&self) -> String {
        if self.new_entry.folder.trim().is_empty() {
            format!("{}.md", self.new_entry.name.trim())
        } else {
            format!(
                "{}/{}.md",
                self.new_entry.folder.trim().trim_end_matches('/'),
                self.new_entry.name.trim()
            )
        }
    }

    fn new_path_changed(&mut self) {
        self.new_error = None;
        let _ = self.kept.take_new_draft();
    }

    pub fn set_new_name(&mut self, words: &str) {
        if self.new_entry.name != words {
            self.new_entry.name = words.to_owned();
            self.new_path_changed();
        }
    }

    pub fn set_new_kind(&mut self, kind: &str) {
        if self.new_entry.kind != kind {
            if !self.new_entry.custom_folder() {
                self.new_entry.folder = kind_folder(kind).into();
            }
            self.new_entry.kind = kind.to_owned();
            self.new_path_changed();
        }
    }

    pub fn set_new_place(&mut self, place: OwnerKey) {
        // Keep the pressed key even when it just went away. `new_place_now`
        // rechecks it on display and on create, and never falls back to another owner.
        if self.new_entry.destination != Some(place) {
            self.new_entry.destination = Some(place);
            self.new_path_changed();
        }
    }

    pub fn set_new_folder(&mut self, words: &str) {
        if self.new_entry.folder != words {
            self.new_entry.folder = words.to_owned();
            self.new_path_changed();
        }
        self.new_entry.folder_changed = true;
    }

    pub fn default_folder(&self) -> bool {
        !self.new_entry.custom_folder()
    }

    pub fn toggle_new_used(&mut self) {
        self.new_entry.not_used = !self.new_entry.not_used;
        let _ = self.kept.take_new_draft();
    }

    /// Escape hides the form. Its fields still belong to this campaign's draft.
    pub fn hide_new_entry(&mut self) {
        self.form = Form::Closed;
        if !self.new_entry.changed() {
            self.new_entry = NewEntry::default();
        }
        self.new_error = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn close_new_entry(&mut self) {
        self.finish_new_entry();
    }

    /// Cancel and successful creation finish this draft.
    fn finish_new_entry(&mut self) {
        self.new_entry = NewEntry::default();
        self.hide_new_entry();
    }

    /// Create entry (`new_entry`'s create).
    pub fn create_entry(&mut self, campaigns: &Campaigns) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        if self.dirty() || self.new_entry.name.trim().is_empty() {
            return;
        }
        let Some(owner) = self.new_place_now(campaigns) else {
            return;
        };
        if self.new_choice_block(&owner, campaigns).is_some() {
            return;
        }
        let relative = self.new_relative();
        let name = self.new_entry.name.trim();
        if name.contains(['/', '\\', '\n', '\r']) || name == "." || name == ".." {
            self.new_error = Some(PageError::Own(NAME_WITHOUT_SEPARATORS.clone()));
            return;
        }
        let path = relative;
        let text = note_text(name, &self.new_entry.kind, None);
        let root = owner.root().expect("a writable owner").to_path_buf();
        #[allow(clippy::disallowed_methods, reason = "create an entry in a free file")]
        let result = loaded
            .whole
            .create(owner.key(), !self.new_entry.not_used, campaigns, || {
                splat_content_ui::file_act::save_entry(&root, &path, None, &text)
            });
        match result {
            Ok(((entry, wrote), usage)) => {
                self.created_entry(owner, entry, wrote, usage, campaigns)
            }
            Err(e) => {
                self.stale |= self.whole_package(&owner);
                self.new_error = Some(e.into());
            }
        }
    }

    /// A completed write owns its Undo even if the destination changed before we could open it.
    pub(super) fn created_entry(
        &mut self,
        owner: Owner,
        entry: Entry,
        wrote: splat_content_ui::file_act::Wrote,
        usage: crate::content_workspace::EntryUse,
        campaigns: &Campaigns,
    ) {
        let root = owner.root().expect("a writable owner").to_path_buf();
        let active = matches!(usage, crate::content_workspace::EntryUse::Active(..));
        let text = wrote.written().to_owned();
        let made = crate::content_workspace::Made::new(wrote.into_act(), &root, campaigns);
        let made = match Self::entry_choice(usage) {
            Ok(Some(choice)) => {
                self.error = None;
                made.with_choice(choice)
            }
            used => {
                self.error = used.err();
                made
            }
        };
        if let Some(warning) = made.act().warning() {
            self.error = Some(match self.error.take() {
                Some(PageError::Because { own, cause, .. }) => {
                    PageError::because(&own, format!("{cause} {warning}"))
                }
                _ => PageError::after_write(warning),
            });
        }
        self.kept.set_made(kept::MadeResult {
            made,
            words: crate::sentence!("Created “{}”.", entry.name),
            step: UndoStep::of(Verb::Create, entry.name.clone()),
        });
        self.content_changed.reload(Some(root.clone()));
        if let Err(reason) = note_path(&root, &entry.path) {
            self.error = Some(match self.error.take() {
                Some(PageError::Because { own, cause, .. }) => {
                    PageError::because(&own, format!("{cause} {reason}"))
                }
                Some(PageError::AfterWrite(warning)) => format!("{reason} {warning}").into(),
                _ => reason.into(),
            });
            self.finish_new_entry();
            return;
        }
        let l = self.loaded.as_mut().unwrap();
        if active && let (Some(uses), Some(chosen)) = (&mut l.uses, &mut l.chosen) {
            uses.insert(entry.id);
            chosen.insert(entry.id);
        }
        let at = l.apply(NoteChange::Add(Note::from_entry(
            entry,
            text.clone(),
            owner,
        )));
        let opened = at.note();
        self.matches = None;
        self.open_note = opened.map(|i| OpenNote::new(l.note_at(i)));
        self.list_move = Some(ListMove::Reveal);
        self.search.clear();
        self.section = Section::All;
        self.source = true;
        let _ = self.draft.replace(text);
        self.focus_hp = self.new_entry.kind == "creature";
        self.focus_body = !self.focus_hp;

        if opened.is_some_and(|i| !l.in_scope(&l.notes[i], self.scope)) {
            self.scope = Scope::All;
        }
        self.followed_entry();
        self.finish_new_entry();
    }

    /// Manage packages, this frame. It also ends a copied folder's state when the path left it.
    pub fn package_form_view(&mut self, campaigns: &Campaigns) -> PackageFormView {
        if self.package.copy.as_ref().is_some_and(|copy| {
            Path::new(self.package.path.trim())
                .canonicalize()
                .ok()
                .as_ref()
                != Some(&copy.path)
        }) {
            self.package.copy = None;
            self.package.naming = false;
        }
        let lock = self.package_lock();
        let add_reason = lock
            .or(self.package.copy.is_some().then_some(PackageReason::Copy))
            .or(self
                .package
                .path
                .trim()
                .is_empty()
                .then_some(PackageReason::NoFolder));
        let campaign = campaigns.active_campaign().is_some();
        let copy = self.package.copy.as_ref().map(|copy| {
            let name = campaigns
                .modules()
                .iter()
                .find(|m| m.id == copy.id)
                .map_or(copy.name.as_str(), |m| m.name.as_str());
            let warning = crate::sentence!("This folder is a copy of {}.", name);
            let chosen = !self.package.copy_not_used;
            CopyView {
                warning: fault_line(&LibraryFault::Warning(&warning)).1,
                naming: self.package.naming,
                id: copy.id.to_string(),
                repair_blocked: self.page_lock().map(|reason| reason.as_str().to_owned()),
                name: self.package.copy_name.clone(),
                chosen: campaign.then_some(chosen),
                help: if chosen {
                    "Uses every entry in this package, including future entries."
                } else {
                    "This campaign keeps the original. The copy is registered but not chosen."
                },
                register_blocked: self
                    .package_lock()
                    .or(self
                        .package
                        .copy_name
                        .trim()
                        .is_empty()
                        .then_some(PackageReason::NoName))
                    .map(|reason| reason_words(reason).to_owned())
                    .or_else(|| {
                        campaigns
                            .selection_block()
                            .filter(|_| chosen)
                            .map(str::to_owned)
                    }),
            }
        });
        let parent = self.package_parent(campaigns);
        let reason = lock.or(self
            .package
            .creation
            .name
            .trim()
            .is_empty()
            .then_some(PackageReason::NoName));
        let namespace = Self::namespace(&self.package.creation.name);
        let reason = reason.map(reason_words).or_else(|| {
            package_path_problem(
                &parent.join(&namespace),
                &self.package.creation.name,
                &namespace,
            )
        });
        let reason = reason.or_else(|| {
            if self.package.creation.not_used {
                None
            } else {
                campaigns.selection_block()
            }
        });
        let creation = design::layout::Creation::new(reason, || {
            Some(format!("Will create {}", parent.join(namespace).display()))
        });
        PackageFormView {
            path: self.package.path.clone(),
            add_blocked: add_reason.map(|reason| reason_words(reason).to_owned()),
            browse_blocked: lock.map(|_| "Browse waits for the reason below.".to_owned()),
            copy,
            name: self.package.creation.name.clone(),
            folder: parent.display().to_string(),
            creation,
            discard: self.package.creation.changed(),
            chosen: campaign.then_some(!self.package.creation.not_used),
            registered: campaigns
                .labeled_packages()
                .map(|(m, label)| (m.clone(), label))
                .collect(),
            unregister_blocked: self.page_locked().map(str::to_owned),
        }
    }

    fn package_parent(&mut self, campaigns: &Campaigns) -> PathBuf {
        let default_parent = || {
            campaigns
                .modules()
                .last()
                .and_then(|module| module.path.parent())
                .map(Path::to_path_buf)
                .or_else(|| {
                    campaigns
                        .package_folder("new_package")
                        .ok()
                        .and_then(|p| p.parent().map(Path::to_path_buf))
                })
                .unwrap_or_default()
        };
        self.package
            .creation
            .folder
            .get_or_insert_with(default_parent)
            .clone()
    }

    fn namespace(name: &str) -> String {
        name.trim()
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    }

    /// Close and Escape hide both sections. Only Discard or a successful
    /// submission ends the work in its own section.
    pub fn close_package_form(&mut self) {
        self.form = Form::Closed;
    }

    pub(super) fn finish_package_registration(&mut self) {
        self.package.path.clear();
        self.package.copy = None;
        self.package.copy_name.clear();
        self.package.naming = false;
        self.package.copy_not_used = false;
        if !self.package.creation.changed() {
            self.close_package_form();
        }
    }

    pub fn set_package_path(&mut self, words: &str) {
        self.package.path = words.to_owned();
    }

    pub fn browse_package_path(&mut self) {
        if self.package_lock().is_none()
            && let Some(path) = crate::hermetic::pick_folder()
        {
            self.package.path = path.display().to_string();
        }
    }

    /// Add folder: register the folder, or find that it is a copy of a registered package.
    pub fn add_package_folder(&mut self, campaigns: &mut Campaigns) {
        if self.package_lock().is_some()
            || self.package.copy.is_some()
            || self.package.path.trim().is_empty()
        {
            return;
        }
        match local_module(Path::new(self.package.path.trim())).and_then(|module| {
            if let Some(original) = campaigns
                .modules()
                .iter()
                .find(|m| m.id == module.id && m.path != module.path)
            {
                self.package.copy_name = format!("{} copy", original.name);
                self.package.naming = false;
                self.package.copy_not_used = campaigns
                    .active_campaign()
                    .and_then(|campaign| CampaignDocument::load(&campaign).ok())
                    .is_some_and(|document| {
                        document
                            .selections
                            .iter()
                            .any(|selection| selection.package.id == Some(module.id))
                    });
                self.package.copy = Some(module);
                self.error = None;
                return Ok(None);
            }
            campaigns.register_module(module.clone())?;
            Ok(Some(module))
        }) {
            Ok(Some(module)) => {
                self.scope = Scope::Package(module.id);
                self.finish_package_registration();
                self.stale = true;
            }
            Ok(None) => {}
            Err(error) => self.error = Some(error.into()),
        }
    }

    /// `Register as a new package`: the name form opens.
    pub fn open_copy_name(&mut self) {
        if self.page_lock().is_none() {
            self.package.naming = true;
        }
    }

    pub fn cancel_copy_name(&mut self) {
        self.package.naming = false;
    }

    pub fn set_copy_name(&mut self, words: &str) {
        self.package.copy_name = words.to_owned();
    }

    pub fn toggle_copy_used(&mut self) {
        self.package.copy_not_used = !self.package.copy_not_used;
    }

    /// Register: the copy gets a new identity and is registered.
    pub fn register_copied_package(&mut self, campaigns: &mut Campaigns) {
        if self.package_lock().is_some() || self.package.copy_name.trim().is_empty() {
            return;
        }
        if let Err(error) = self.register_copy(campaigns) {
            self.error = Some(error.into());
        }
    }

    fn edit_new_package(&mut self) -> &mut NewPackage {
        let _ = self.kept.take_package_draft();
        &mut self.package.creation
    }

    pub fn set_package_name(&mut self, words: &str) {
        self.edit_new_package().name = words.to_owned();
    }

    pub fn set_package_folder(&mut self, words: &str, campaigns: &Campaigns) {
        if words != self.package_parent(campaigns).display().to_string() {
            let form = self.edit_new_package();
            form.folder = Some(PathBuf::from(words));
            form.folder_changed = true;
        }
    }

    pub fn browse_package_folder(&mut self) {
        if let Some(chosen) = crate::hermetic::pick_folder() {
            let form = self.edit_new_package();
            form.folder = Some(chosen);
            form.folder_changed = true;
        }
    }

    pub fn toggle_package_used(&mut self) {
        let form = self.edit_new_package();
        form.not_used = !form.not_used;
    }

    pub(super) fn can_restore_package(&self, campaigns: &Campaigns) -> bool {
        self.kept
            .package_draft()
            .is_some_and(|(owner, _)| *owner == campaigns.active_id())
            && !self.package.creation.changed()
    }

    pub fn discard_package(&mut self, campaigns: &Campaigns) {
        if self.form == Form::Packages && self.package.creation.changed() {
            self.kept.set_package_draft((
                campaigns.active_id(),
                std::mem::take(&mut self.package.creation),
            ));
        }
    }

    /// Create package: the folder and its manifest, registered, chosen when asked; the New
    /// entry form opens in it.
    pub fn create_package(&mut self, campaigns: &mut Campaigns) {
        if self.package_lock().is_some() || self.package.creation.name.trim().is_empty() {
            return;
        }
        let namespace = Self::namespace(&self.package.creation.name);
        let root = self.package_parent(campaigns).join(&namespace);
        if package_path_problem(&root, &self.package.creation.name, &namespace).is_some() {
            return;
        }
        match campaigns.create_package(
            &root,
            &self.package.creation.name,
            &namespace,
            !self.package.creation.not_used,
        ) {
            Ok(CreatedPackage {
                module,
                choice_failure,
                warning,
            }) => {
                if let Some((campaign, reason)) = choice_failure {
                    let words = crate::sentence!(
                        "Created and registered “{}” in {}. Choose it in Campaign → Packages.",
                        module.name,
                        root.display()
                    );
                    self.package_choice_failure =
                        Some((campaign, module.id, PageError::because(&words, reason)));
                }
                self.content_changed
                    .reload(campaigns.active_campaign().map(|c| c.path));
                self.scope = Scope::Package(module.id);
                self.package.creation = NewPackage::default();
                if self.package.path.is_empty() {
                    self.open_new_entry();
                }
                self.error = warning;
                self.stale = true;
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    /// The row identifies the registration, including its folder. A stale press
    /// must not remove a replacement that happens to have the same package ID.
    pub fn ask_unregister(&mut self, module: &Module, campaigns: &mut Campaigns) {
        if self.page_locked().is_some() || !campaigns.modules().contains(module) {
            return;
        }
        let reason = unregister_users(module, campaigns).map(|words| UnregisterReason {
            label: registered_label(module, campaigns),
            count: self
                .loaded
                .as_ref()
                .map_or(0, |l| unregister_count(&l.notes, module.id)),
            words,
        });
        if let Some(target) = self.unregister_review.request(module.clone(), reason) {
            self.unregister(target, campaigns);
        }
    }

    pub fn unregister_view(&self) -> Option<UnregisterView> {
        let review = self.unregister_review.review()?;
        let module = &review.target;
        let count = review.reason.count;
        Some(UnregisterView {
            question: review.question,
            title: format!("Unregister {}?", review.reason.label),
            words: format!(
                "{} {} Splat’s lists. Campaigns lose access to these entries.",
                design::count(count, "entry", "entries"),
                if count == 1 { "leaves" } else { "leave" },
            ),
            reason: review.reason.words.clone(),
            folder: format!("The files stay in {}.", module.path.display()),
        })
    }

    pub fn keep_package(&mut self, shown: design::removal::Question) {
        let _ = self.unregister_review.answer(shown);
    }

    pub fn confirm_unregister(
        &mut self,
        shown: design::removal::Question,
        campaigns: &mut Campaigns,
    ) {
        if let Some(module) = self.unregister_review.answer(shown)
            && self.page_locked().is_none()
            && campaigns.modules().contains(&module)
        {
            self.unregister(module, campaigns);
        }
    }

    pub fn unregister_open(&self) -> bool {
        self.unregister_review.review().is_some()
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How often the unregister confirmation read every package (`unregister_users`).
    pub static UNREGISTER_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn registered_label(module: &Module, campaigns: &Campaigns) -> String {
    campaigns
        .labeled_packages()
        .find(|(m, _)| *m == module)
        .map_or_else(|| module.name.clone(), |(_, label)| label)
}

/// Name every registered campaign that uses this package. A failed check still asks first.
fn unregister_users(module: &Module, campaigns: &Campaigns) -> Option<String> {
    #[cfg(any(test, feature = "test-support"))]
    UNREGISTER_READS.with(|reads| reads.set(reads.get() + 1));
    // Read each package once. Resolve each campaign against its own private
    // copies, which can take precedence over a package in a link by name.
    let modules = campaigns.modules();
    let packages: Vec<_> = modules
        .iter()
        .map(|m| content::read_folder(&m.path))
        .collect();
    let mut reasons: Vec<_> = campaigns
        .labeled_campaigns()
        .filter_map(|(campaign, label)| {
            let mut folders = packages.clone();
            folders.push(crate::content_workspace::read_campaign_folder(
                &campaign.path,
            ));
            match crate::content_workspace::Catalogue::from_folders(
                modules,
                Some(campaign),
                folders,
            ) {
                Ok(catalogue) => campaign_users_of(module, &catalogue, &label),
                Err(_) => Some(format!(
                    "Splat could not check which entries in {label} use this package."
                )),
            }
        })
        .collect();
    let restorable = modules
        .iter()
        .zip(&packages)
        .find(|(m, _)| *m == module)
        .and_then(|(_, folder)| folder.as_ref().ok())
        .and_then(|folder| module_from_entries(module.path.clone(), &folder.entries).ok());
    if restorable
        .as_ref()
        .is_none_or(|found| found.id != module.id)
    {
        reasons.push("Undo needs the original package folder and a readable manifest.".into());
    }
    (!reasons.is_empty()).then(|| reasons.join(" "))
}

fn campaign_users_of(
    module: &Module,
    catalogue: &crate::content_workspace::Catalogue,
    campaign: &str,
) -> Option<String> {
    let selection =
        crate::content_workspace::PackageSelection::all(Some(module.name.clone()), module.id);
    let usage = selection.campaign_users(catalogue, catalogue.campaign_files.as_deref(), None);
    let mut users = usage.notes;
    if let Some(path) = catalogue.package_selection_path(module.id)
        && !users.iter().any(|(_, name)| name == path)
    {
        users.insert(0, (None, path.to_owned()));
    }
    let incomplete = usage.partial || !usage.unknown.is_empty();
    if users.is_empty() {
        return incomplete.then(|| format!("Splat could not check every note in {campaign}."));
    }
    let mut names = Vec::new();
    for id in users.iter().filter_map(|(id, _)| id.as_ref()) {
        if let Some(user) = catalogue.entries.get(id) {
            // The entries a user names; one whose requirements are unknown names none here,
            // and the users list above still names the note.
            let content::Requirements::Known(references) =
                content::required_references(&user.entry)
            else {
                continue;
            };
            for reference in references {
                if let Ok(id) = catalogue.resolve(&reference)
                    && let Some(entry) = catalogue.entries.get(&id)
                    && entry.owner == module.id
                {
                    names.push(entry.entry.name.clone());
                }
            }
        }
    }
    names.sort();
    names.dedup();
    let users: Vec<_> = users.into_iter().map(|(_, name)| name).collect();
    // A link names no field: then the entries are the package's.
    let used = if names.is_empty() {
        "its entries".to_owned()
    } else {
        name_list(&names)
    };
    let mut reason = format!("{campaign} uses {used}, in {}.", name_list(&users));
    if incomplete {
        reason.push_str(" Splat could not check every note.");
    }
    Some(reason)
}

/// The entry list's rows by their notes (`Library::list_rows`): a row's id is its note's number
/// in the notes' layout, so a load or a Remove (a new layout) ends it. Finding a note's row reads
/// the matches' own index (`Found::row_of`), never the rows one by one.
pub struct ListRows {
    found: Arc<index::Found>,
    layout: Layout,
}

impl ListRows {
    /// The id of row `row`'s note.
    pub fn id(&self, row: usize) -> Option<String> {
        Some(format!("{:?}#{}", self.layout, self.found.note(row)?))
    }

    /// The row of the note whose id is `id`, if the list has it.
    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.found.row_of(Self::note_of(id, self.layout)?)
    }

    /// The note number in `id`, when `id` is of `layout`.
    fn note_of(id: &str, layout: Layout) -> Option<usize> {
        let (of, at) = id.rsplit_once('#')?;
        (of == format!("{layout:?}")).then_some(())?;
        at.parse().ok()
    }
}

/// The Library row's entry as it hands it on: its owner's folder, its file there, its id. Two
/// packages can each hold one path under one id, and the folder tells them apart.
pub(super) fn entry_file(note: &Note) -> Option<crate::lookup::EntryFile> {
    let entry = note.entry.as_ref()?;
    Some(crate::lookup::EntryFile {
        folder: crate::lookup::Folder::from(&note.owner.key()),
        path: entry.path.clone(),
        id: entry.id,
        heading: None,
    })
}
