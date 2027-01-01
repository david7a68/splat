//! What is wrong with the Library's files, by file. A changed note is checked alone.
use super::*;
use content::{Reference, Report};
use std::sync::{Arc, OnceLock};

#[derive(Clone)]
pub(super) struct Problem {
    text: String,
    /// What the row says. Without it the row says only that the note needs fixing.
    mark: Option<String>,
}

/// A row of the menu of files to fix. Without a file it only tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub file: Option<FileId>,
    pub words: String,
}

#[derive(Default)]
pub struct Issues {
    pub rows: Vec<Issue>,
    pub files: usize,
    pub unreadable: bool,
}

#[derive(Default)]
pub(super) struct Broken {
    generation: Option<u64>,
    counts: BTreeMap<usize, usize>,
    pub(super) stale: BTreeSet<usize>,
    issues: Option<Arc<Issues>>,
}

const TAG: &str = "\u{0}note:";

fn from_report(report: Report) -> impl Iterator<Item = content::Diagnostic> {
    report.errors.into_iter().chain(report.warnings)
}

/// Which readers need more than the changed file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Recheck {
    /// Other notes can have new problems.
    LibraryAndCampaign,
    /// The Library has checked this entry. Campaign choices or package review can change.
    Campaign,
    /// Only the private item's words or rarity changed. Lookup still needs the file.
    Neither,
}

/// The parser flags unread rarity values. A custom rarity can have its own text.
/// Keep all other fields, including containment, which other notes can rely on.
fn fields_without_rarity(entry: &Entry) -> Option<serde_yaml_ng::Mapping> {
    if !entry.inventory.is_empty() || !entry.inventory_containers.is_empty() {
        return None;
    }
    let mut fields = (*entry.fields).clone();
    let item = fields.get_mut("splat_item")?.as_mapping_mut()?;
    // Ordinary equipment may have no rarity. Keep the key when present,
    // so adding or removing it still asks for a full check.
    if let Some(rarity) = item.get_mut("rarity") {
        rarity.as_str()?;
        *rarity = serde_yaml_ng::Value::Null;
    }
    (!item.contains_key("rarity_text")).then_some(fields)
}

/// Both readers check the file identity and requirements. Campaign also uses the
/// item's name. The campaign package can merge item facts.
pub(crate) fn same_item_except_rarity(a: &Entry, b: &Entry) -> bool {
    a.kind == "item"
        && a.name == b.name
        && !splat::character::campaign_package::in_folder(&a.path)
        && fields_without_rarity(a)
            .zip(fields_without_rarity(b))
            .is_some_and(|(a, b)| a == b)
}

impl Loaded {
    fn definition(&self, reference: &Reference) -> Option<&Entry> {
        static PAGES: OnceLock<HashMap<String, usize>> = OnceLock::new();
        let pages = PAGES.get_or_init(|| {
            let pages = content::builtin::entries().iter().enumerate();
            pages
                .flat_map(|(at, entry)| own_names(entry).map(move |name| (name, at)))
                .collect()
        });
        match pages.get(&named(reference)) {
            Some(&at) => content::builtin::entries().get(at),
            None => self.notes[*self.at(What::Is, &named(reference)).last()?]
                .entry
                .as_ref(),
        }
    }

    /// Check every note against every other.
    pub(super) fn check_all(&self) -> BTreeMap<usize, Vec<Problem>> {
        let entries: Vec<_> = self
            .notes
            .iter()
            .enumerate()
            .filter_map(|(at, note)| {
                let mut entry = note.entry.clone()?;
                entry.path = format!("{TAG}{at}");
                Some(entry)
            })
            .collect();
        let entries: Vec<&Entry> = entries.iter().chain(content::builtin::entries()).collect();
        let mut found = HashMap::<usize, Vec<String>>::new();
        let mut problems = BTreeMap::new();
        for check in from_report(content::validate_all(&entries)) {
            // A built-in page is right in every release.
            if let Some(at) = check.path.strip_prefix(TAG).and_then(|at| at.parse().ok()) {
                found.entry(at).or_default().push(check.message);
            }
        }
        for at in 0..self.notes.len() {
            let own = self.problems_of(at, found.remove(&at).unwrap_or_default());
            if !own.is_empty() {
                problems.insert(at, own);
            }
        }
        problems
    }

    /// Check one changed note against the current definitions.
    pub(super) fn recheck(&mut self, at: usize, old: &Note) -> Recheck {
        let mut report = Report::default();
        if let Some(entry) = &self.notes[at].entry {
            let later = |name: &str| self.at(What::Is, name).first().is_some_and(|&n| n < at);
            let id = later(&entry.id.to_string());
            content::validate_identity(
                entry,
                id,
                entry.key.as_deref().is_some_and(later),
                &mut report,
            );
            content::validate_contents(&[entry], |r| self.definition(r), &mut report);
        }
        let found = from_report(report).map(|check| check.message).collect();
        let old_problems = match self.problems_of(at, found) {
            own if own.is_empty() => self.problems.remove(&at),
            own => self.problems.insert(at, own),
        };
        let (Some(a), Some(b)) = (&old.entry, &self.notes[at].entry) else {
            return Recheck::LibraryAndCampaign;
        };
        let same = |field| a.fields.get(field) == b.fields.get(field);
        let required = needs(a);
        if old.owner != self.notes[at].owner
            || old.path != b.path
            || (a.id, &a.key, &a.kind) != (b.id, &b.key, &b.kind)
            || ["campaign", "package", "container"].contains(&a.kind.as_str())
            || !same("splat_resources")
            || !same("splat_conversion")
            || required != needs(b)
            || a.name != b.name && a.fields.conversion_heading().parent.is_some()
        {
            return Recheck::LibraryAndCampaign;
        }
        if matches!(old.owner, Owner::Campaign(_))
            && required.is_some()
            && old_problems.is_none()
            && !self.has_problem(at)
            && !self.doubled.contains_key(&at)
            && self.load_errors.is_empty()
            && self.campaign_repair.is_none()
            && same_item_except_rarity(a, b)
        {
            Recheck::Neither
        } else if same("splat_item") {
            Recheck::Campaign
        } else {
            Recheck::LibraryAndCampaign
        }
    }

    fn problems_of(&self, at: usize, found: Vec<String>) -> Vec<Problem> {
        let note = &self.notes[at];
        let of = |text| Problem { text, mark: None };
        let mut problems: Vec<_> = found.into_iter().map(of).collect();
        if let Some(error) = &note.error {
            let readable = note.fault.is_none() && !note.manifest_gone();
            let repair = note.repair_problem(&note.text);
            let correction = repair.0.filter(|_| readable && repair.1.is_some());
            problems.push(of(correction.unwrap_or_else(|| error.clone())));
        }
        if let Some(entry) = note.entry.as_ref().filter(|_| note.owner.editable()) {
            problems.extend(entry.flags.iter().map(|flag| of(flag.message.clone())));
            let tables = crate::roll_table::fault_count(&entry.body);
            if tables > 0 {
                let text = design::count(tables, "table fault", "table faults");
                let mark = Some(text.clone());
                problems.push(Problem { text, mark });
            }
            if let Some((text, _)) = presentation::heading_differs(entry) {
                let mark = Some("First heading differs".to_owned());
                problems.push(Problem { text, mark });
            }
        }
        problems
    }

    pub fn has_problem(&self, at: usize) -> bool {
        self.problems.contains_key(&at)
    }

    /// The words before a row's subtitle for a file that needs the DM.
    pub(super) fn row_mark(
        &self,
        at: usize,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Option<String> {
        let problems = self.problems.get(&at).map_or(&[][..], Vec::as_slice);
        let note = &self.notes[at];
        let own = problems.iter().filter_map(|problem| problem.mark.clone());
        let mut marks: Vec<_> = own.collect();
        let broken = index.map_or(0, |index| broken_links(note, index));
        if broken > 0 {
            marks.push(design::count(broken, "broken link", "broken links"));
        }
        if let Some(&count) = self.doubled.get(&at) {
            marks.push(crate::world::IdentityNoun::Entry.warning(count));
        }
        let entry = note.entry.as_ref();
        marks.extend(entry.and_then(presentation::values_not_read));
        if marks.is_empty() && !problems.is_empty() && entry.is_some() && !note.is_manifest() {
            marks.push("Needs fixing".to_owned());
        }
        (!marks.is_empty()).then(|| marks.join(" · "))
    }

    /// The files to fix. It is made again only after a change of a note or of what links lead to.
    pub fn issues(&self, index: Option<&Arc<crate::lookup::ContentIndex>>) -> Arc<Issues> {
        let mut broken = self
            .broken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let broken = &mut *broken;
        let generation = index.map(|index| index.link_generation);
        if broken.generation != generation {
            match index
                .zip(broken.generation)
                .and_then(|(index, at)| index.changed_links(at))
            {
                Some(names) => {
                    let notes = names.iter().flat_map(|name| self.at(What::Link, name));
                    broken.stale.extend(notes);
                }
                None => broken.stale.extend(0..self.notes.len()),
            }
            broken.generation = generation;
        }
        if !broken.stale.is_empty() {
            broken.issues = None;
        }
        for at in std::mem::take(&mut broken.stale) {
            match index.map_or(0, |index| broken_links(&self.notes[at], index)) {
                0 => broken.counts.remove(&at),
                count => broken.counts.insert(at, count),
            };
        }
        let make = || Arc::new(self.make_issues(&broken.counts));
        Arc::clone(broken.issues.get_or_insert_with(make))
    }

    fn make_issues(&self, broken: &BTreeMap<usize, usize>) -> Issues {
        let errors = self.load_errors.iter();
        let outside = errors.map(|words| format!("{words}\n{}.", design::RELOAD));
        let mut rows: Vec<_> = outside.map(|words| Issue { file: None, words }).collect();
        let mut files: BTreeSet<_> = self.doubled.keys().copied().collect();
        let outside = rows.len();
        for (&at, problems) in &self.problems {
            let note = &self.notes[at];
            let label = self.file_label(note);
            files.insert(at);
            rows.extend(problems.iter().map(|problem| Issue {
                file: Some(note.file()),
                words: format!("{label}: {}", problem.text),
            }));
        }
        for (&at, &count) in broken {
            let note = &self.notes[at];
            let links = design::count(count, "broken link", "broken links");
            let words = format!("{}: {links}", self.file_label(note));
            files.insert(at);
            rows.push(Issue {
                file: Some(note.file()),
                words,
            });
        }
        let unread = |at| {
            let note: &Note = &self.notes[at];
            note.entry.is_none() && !note.manifest_gone()
        };
        Issues {
            rows,
            files: outside + files.len(),
            unreadable: self.problems.keys().any(|&at| unread(at)),
        }
    }
}

fn broken_links(note: &Note, index: &crate::lookup::ContentIndex) -> usize {
    match &note.entry {
        Some(entry) if note.owner.editable() && !note.is_manifest() => {
            index.broken_link_count(&entry.body, &crate::lookup::NoteFile::of(entry))
        }
        _ => 0,
    }
}
