//! What is wrong with the Library's files, by file. A changed note is checked alone.
use super::*;
use content::{Reference, Report};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum About {
    Heading,
    Tables(usize),
    Other,
}

#[derive(Clone)]
pub(super) struct Problem {
    about: About,
    text: String,
    correction: Option<String>,
}

/// A row of the menu of files to fix. Without a file it only tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub file: Option<FileId>,
    pub words: String,
    pub full: String,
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

    /// Check one changed note. The answer is false when other notes can have new problems.
    pub(super) fn recheck(&mut self, at: usize, old: &Note) -> bool {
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
        match self.problems_of(at, found) {
            own if own.is_empty() => self.problems.remove(&at),
            own => self.problems.insert(at, own),
        };
        let (Some(a), Some(b)) = (&old.entry, &self.notes[at].entry) else {
            return false;
        };
        let same = |field| a.fields.get(field) == b.fields.get(field);
        old.owner == self.notes[at].owner
            && old.path == b.path
            && (a.id, &a.key, &a.kind) == (b.id, &b.key, &b.kind)
            && !["campaign", "package", "container"].contains(&a.kind.as_str())
            && ["splat_item", "splat_resources", "splat_conversion"]
                .into_iter()
                .all(same)
            && (a.name == b.name || a.fields.conversion_heading().parent.is_none())
    }

    fn problems_of(&self, at: usize, found: Vec<String>) -> Vec<Problem> {
        let note = &self.notes[at];
        let of = |about, text| Problem {
            about,
            text,
            correction: None,
        };
        let mut problems: Vec<_> = found
            .into_iter()
            .map(|text| of(About::Other, text))
            .collect();
        if let Some(error) = &note.error {
            let readable = note.fault.is_none() && !note.manifest_gone;
            let repair = crate::content_workspace::repair_problem(&note.path, &note.text);
            problems.push(Problem {
                correction: repair.0.filter(|_| readable && repair.1.is_some()),
                ..of(About::Other, error.clone())
            });
        }
        if let Some(entry) = note.entry.as_ref().filter(|_| note.owner.editable()) {
            problems.extend(
                entry
                    .flags
                    .iter()
                    .map(|f| of(About::Other, f.message.clone())),
            );
            let tables = crate::roll_table::fault_count(&entry.body);
            if tables > 0 {
                let words = design::count(tables, "table fault", "table faults");
                problems.push(of(About::Tables(tables), words));
            }
            if let Some((old, _)) = presentation::heading_fix(&note.text, entry) {
                let name = &entry.name;
                let words = format!("The first heading says {old}, but the name is {name}.");
                problems.push(of(About::Heading, words));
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
        let mut marks = Vec::new();
        for problem in problems {
            if let About::Tables(count) = problem.about {
                marks.push(design::count(count, "table fault", "table faults"));
            }
        }
        if let Some(broken) = index
            .map(|index| broken_links(note, index))
            .filter(|n| *n > 0)
        {
            marks.push(design::count(broken, "broken link", "broken links"));
        }
        if self.doubled.contains(&at) {
            marks.push(SAME_ENTRY.to_owned());
        }
        if problems
            .iter()
            .any(|problem| problem.about == About::Heading)
        {
            marks.push("First heading differs".to_owned());
        }
        if marks.is_empty() && !problems.is_empty() && note.entry.is_some() && !note.is_manifest() {
            marks.push("Needs fixing".to_owned());
        }
        (!marks.is_empty()).then(|| format!("{} {}", icons::WARN, marks.join(" · ")))
    }

    /// The files to fix. It is made again only after a change of a note or of what links lead to.
    pub fn issues(&self, index: Option<&Arc<crate::lookup::ContentIndex>>) -> Arc<Issues> {
        let mut broken = self
            .broken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let broken = &mut *broken;
        let generation = index.map(|index| index.link_generation());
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
        let mut rows: Vec<_> = self
            .load_errors
            .iter()
            .map(|text| Issue {
                file: None,
                words: text.clone(),
                full: text.clone(),
            })
            .collect();
        let mut files: BTreeSet<_> = self.doubled.clone();
        let outside = rows.len();
        for (&at, problems) in &self.problems {
            let note = &self.notes[at];
            let label = self.file_label(note);
            files.insert(at);
            rows.extend(problems.iter().map(|problem| {
                let full = format!("{label}: {}", problem.text);
                let words = problem
                    .correction
                    .as_ref()
                    .map(|words| format!("{label}: {words}"));
                Issue {
                    file: Some(note.file()),
                    words: words.unwrap_or(full.clone()),
                    full,
                }
            }));
        }
        for (&at, &count) in broken {
            let note = &self.notes[at];
            let links = design::count(count, "broken link", "broken links");
            let words = format!("{}: {links}", self.file_label(note));
            files.insert(at);
            rows.push(Issue {
                file: Some(note.file()),
                words: words.clone(),
                full: words,
            });
        }
        let unread = |at| {
            let note: &Note = &self.notes[at];
            note.entry.is_none() && !note.manifest_gone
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
