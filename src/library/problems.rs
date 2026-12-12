//! Library problems are owned by files. An edit replaces only that file's contribution.
//! The menu keeps a snapshot so that a press from an earlier revision cannot open a moved row.
use super::*;
use std::{
    collections::BTreeSet,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Default)]
pub struct IssueLines(imbl::OrdMap<usize, Vec<Diagnostic>>);

impl IssueLines {
    pub(super) fn entries(&self) -> impl Iterator<Item = &Diagnostic> {
        self.0.values().flatten()
    }
    pub fn iter(&self) -> impl Iterator<Item = &String> {
        self.entries().map(|d| &d.text)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Default)]
pub(super) struct BrokenLinks {
    pub(super) dirty: BTreeSet<usize>,
    rows: Option<Arc<IssueRows>>,
}

pub struct IssueLinks {
    pub(super) made: design::memo::Revision,
    layout: Layout,
    rows: imbl::OrdMap<usize, (NoteAt, usize, String)>,
}

impl IssueLinks {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub(super) fn notes(&self) -> Vec<(usize, usize)> {
        self.rows
            .iter()
            .map(|(&at, (_, count, _))| (at, *count))
            .collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (IssueLink, &String)> {
        self.links_from(0).map(|(_, link, text)| (link, text))
    }

    fn links_from(&self, start: usize) -> impl Iterator<Item = (usize, IssueLink, &String)> {
        self.rows.range(start..).map(|(&at, (note, _, words))| {
            (
                at,
                IssueLink {
                    rows: self.made,
                    note: *note,
                },
                words,
            )
        })
    }
}

/// A page starts at a specific diagnostic, even if one file has more than a page of them.
/// The two maps can seek straight to the right file without walking previous pages.
#[derive(Clone, Copy)]
enum Start {
    Fault(usize, usize),
    Stopped,
    Link(usize),
}

#[derive(Default)]
pub struct IssuePages {
    snapshot: Option<(design::memo::Revision, bool)>,
    starts: Vec<Start>,
    next: Option<Start>,
}

impl IssuePages {
    pub fn number(&self) -> usize {
        self.starts.len() + 1
    }

    pub fn has_next(&self) -> bool {
        self.next.is_some()
    }

    pub fn turn(&mut self, forward: bool) {
        if forward {
            if let Some(next) = self.next.take() {
                self.starts.push(next);
            }
        } else {
            self.starts.pop();
        }
    }

    /// The menu's file, visible correction and full detail, in order. Keep one
    /// lookahead cursor and only the page starts visited in this open menu.
    pub fn rows<'a>(
        &mut self,
        links: &'a IssueLinks,
        lines: &'a IssueLines,
        stopped: Option<&'a String>,
        limit: usize,
    ) -> Vec<(Option<IssueLink>, &'a String, &'a String)> {
        let snapshot = (links.made, stopped.is_some());
        if self.snapshot != Some(snapshot) {
            self.snapshot = Some(snapshot);
            self.starts.clear();
        }
        let start = self.starts.last().copied().unwrap_or(Start::Fault(0, 0));
        let mut rows = Vec::with_capacity(limit);
        self.next = None;
        let mut full = |count, position| {
            if count == limit {
                self.next = Some(position);
                true
            } else {
                false
            }
        };
        if let Start::Fault(first, offset) = start {
            for (&slot, faults) in lines.0.range(first..) {
                // Slot zero holds faults outside the notes.
                let link = slot.checked_sub(1).map(|at| IssueLink {
                    rows: links.made,
                    note: NoteAt {
                        at,
                        layout: links.layout,
                    },
                });
                let skip = if slot == first { offset } else { 0 };
                for (i, fault) in faults.iter().enumerate().skip(skip) {
                    if full(rows.len(), Start::Fault(slot, i)) {
                        return rows;
                    }
                    rows.push((
                        link,
                        fault.correction.as_ref().unwrap_or(&fault.text),
                        &fault.text,
                    ));
                }
            }
        }
        if !matches!(start, Start::Link(_))
            && let Some(text) = stopped
        {
            if full(rows.len(), Start::Stopped) {
                return rows;
            }
            rows.push((None, text, text));
        }
        let first = if let Start::Link(at) = start { at } else { 0 };
        for (at, link, text) in links.links_from(first) {
            if full(rows.len(), Start::Link(at)) {
                break;
            }
            rows.push((Some(link), text, text));
        }
        rows
    }
}

pub struct IssueRows {
    generation: Option<u64>,
    pub lines: Arc<IssueLines>,
    pub links: Arc<IssueLinks>,
    files: imbl::HashSet<FileId>,
}

impl IssueRows {
    pub fn files_to_fix(&self, extra: Option<&FileId>) -> usize {
        self.files.len() + usize::from(extra.is_some_and(|file| !self.files.contains(file)))
    }
}

impl Loaded {
    /// On a body edit only the changed file needs a link scan. A patch of Lookup that
    /// preserves its link targets keeps this generation, even across several edits.
    pub fn issue_rows(&self, index: Option<&Arc<crate::lookup::ContentIndex>>) -> Arc<IssueRows> {
        let generation = index.map(|i| i.link_generation());
        let mut cache = self
            .broken_links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut dirty = std::mem::take(&mut cache.dirty);
        let previous = cache.rows.as_ref().filter(|rows| {
            if rows.generation == generation {
                return true;
            }
            let Some(names) = index.and_then(|index| index.changed_links(rows.generation?)) else {
                return false;
            };
            for name in names {
                if let Some(sources) = self.users().body_links.get(name) {
                    dirty.extend(sources);
                }
            }
            true
        });
        if let Some(rows) = previous
            && dirty.is_empty()
            && rows.generation == generation
        {
            return Arc::clone(rows);
        }
        #[cfg(any(test, feature = "test-support"))]
        ISSUE_ROWS_MADE.set(ISSUE_ROWS_MADE.get() + 1);
        let made = design::memo::Revised::new(()).revision();
        let (mut files, mut rows) = if let Some(rows) = previous {
            (rows.files.clone(), rows.links.rows.clone())
        } else {
            if index.is_some() {
                // Lookup may arrive after the list. Only sources of actual
                // links can add to the file problems already counted below.
                dirty.extend(self.users().body_links.values().flatten().copied());
            }
            (
                self.problem_files
                    .iter()
                    .chain(&self.duplicate_files)
                    .cloned()
                    .collect::<imbl::HashSet<_>>(),
                imbl::OrdMap::new(),
            )
        };
        for at in dirty {
            let note = &self.notes[at];
            let file = Self::file_key(note);
            let count = index
                .zip(note.entry.as_ref())
                .filter(|_| note.owner != Owner::Builtin && !note.is_manifest())
                .map_or(0, |(index, entry)| {
                    #[cfg(test)]
                    LINKS_CHECKED.set(LINKS_CHECKED.get() + 1);
                    index.broken_link_count(&entry.body, &crate::lookup::NoteFile::of(entry))
                });
            if count > 0 {
                rows.insert(
                    at,
                    (
                        self.note_at(at),
                        count,
                        format!(
                            "{}: {}",
                            self.file_label(note),
                            design::count(count, "broken link", "broken links")
                        ),
                    ),
                );
            } else {
                rows.remove(&at);
            }
            if count > 0
                || self.problem_files.contains(&file)
                || self.duplicate_files.contains(&file)
            {
                files.insert(file);
            } else {
                files.remove(&file);
            }
        }
        let rows = Arc::new(IssueRows {
            generation,
            lines: Arc::new(self.diagnostics.clone()),
            links: Arc::new(IssueLinks {
                made,
                layout: self.layout,
                rows,
            }),
            files,
        });
        cache.rows = Some(Arc::clone(&rows));
        rows
    }

    /// Checks all the loaded content as one, so that a reference can resolve to built-in
    /// content or to another package. The check of one package alone cannot see those.
    pub fn refresh_diagnostics(&mut self) {
        self.broken_links = Default::default();
        self.subtitles.take();
        self.link_faults_only.clear();
        self.problem_files.clear();
        self.diagnostics = Default::default();
        let shared = self.shared_paths();
        // The check names a problem by entry path only. An entry whose path another owner shares
        // is checked under a tag that names its note, so its problems stay with its own file.
        let tagged: std::collections::HashMap<usize, Entry> = self
            .notes
            .iter()
            .enumerate()
            .filter(|(_, note)| shared.contains_key(&note.path))
            .filter_map(|(at, note)| {
                let mut entry = note.entry.clone()?;
                entry.path = format!("{SHARED_PATH_TAG}{at}");
                Some((at, entry))
            })
            .collect();
        let entries: Vec<_> = self
            .notes
            .iter()
            .enumerate()
            .filter_map(|(at, n)| tagged.get(&at).or(n.entry.as_ref()))
            // The SRD pages have no notes in the Library, but entries can refer to them.
            .chain(content::builtin::entries())
            .collect();
        #[cfg(test)]
        VALIDATED.set(VALIDATED.get() + self.notes.len());
        let report = content::validate_all(&entries);
        let checks = report.errors.into_iter().chain(report.warnings);
        // Slot zero holds errors outside the list. Each note owns slot at + 1.
        let mut outside: Vec<_> = self
            .load_errors
            .iter()
            .map(|(file, text)| Diagnostic {
                file: file.clone(),
                text: text.clone(),
                correction: None,
            })
            .collect();
        let mut problems = std::collections::HashMap::<usize, Vec<Diagnostic>>::new();
        for check in checks {
            // A path no other note shares has one note: the path index names it.
            let at = match check.path.strip_prefix(SHARED_PATH_TAG) {
                Some(at) => at.parse::<usize>().ok(),
                None => self
                    .duplicate_index()
                    .paths
                    .get(&check.path)
                    .and_then(|notes| notes.first().copied()),
            };
            if let Some(at) = at {
                problems
                    .entry(at)
                    .or_default()
                    .push(self.note_problem(&self.notes[at], &check.message));
            } else {
                outside.push(Diagnostic {
                    file: (OwnerKey::Builtin, check.path.clone()),
                    text: format!("{}: {}", check.path, check.message),
                    correction: None,
                });
            }
        }
        if !outside.is_empty() {
            self.problem_files
                .extend(outside.iter().map(|d| d.file.clone()));
            self.diagnostics.0.insert(0, outside);
        }
        for at in 0..self.notes.len() {
            self.set_problems(at, problems.remove(&at).unwrap_or_default());
        }
        // Every file of a duplicate identity or key counts, as both rows are marked.
        let maps = self.duplicate_index();
        self.duplicate_files = maps
            .ids
            .values()
            .chain(maps.keys.values())
            .filter(|positions| positions.len() > 1)
            .flatten()
            .map(|&at| Self::file_key(&self.notes[at]))
            .collect();
        self.unreadable_counted = self.notes.iter().any(|note| {
            note.entry.is_none()
                && note.error.is_some()
                && note.error.as_deref() != Some(crate::content_workspace::DELETED_MANIFEST)
        });
        self.problems_ready = true;
    }

    /// A body or stat edit does not change what validation of another file sees. Identity
    /// and path changes may affect duplicates and labels. Item definitions can affect the
    /// quantities, contents and resource limits in another inventory.
    pub(super) fn can_follow_problems(&self, old: &Note, at: usize) -> bool {
        let note = &self.notes[at];
        let (Some(a), Some(b)) = (&old.entry, &note.entry) else {
            return false;
        };
        self.problems_ready
            && old.owner == note.owner
            && old.path == note.path
            && note.owner.editable()
            && !note.is_manifest()
            && a.id == b.id
            && a.key == b.key
            && a.kind == b.kind
            && a.kind != "campaign"
            && a.kind != "package"
            && (a.kind != "container"
                || (a
                    .inventory
                    .iter()
                    .map(|row| &row.item)
                    .eq(b.inventory.iter().map(|row| &row.item))
                    && self.duplicates(at).is_empty()))
            && a.fields.get("splat_item") == b.fields.get("splat_item")
            && a.fields.get("splat_resources") == b.fields.get("splat_resources")
            && a.fields.get("splat_conversion") == b.fields.get("splat_conversion")
            && (a.name == b.name || a.fields.conversion_heading().parent.is_none())
    }

    /// The same last definition wins as in validate_all. The SRD pages come after the list.
    fn definition(&self, reference: &content::Reference) -> Option<&Entry> {
        static PAGES: OnceLock<DuplicateIndex> = OnceLock::new();
        let pages = PAGES.get_or_init(|| {
            let mut pages = DuplicateIndex::default();
            for (i, entry) in content::builtin::entries().iter().enumerate() {
                pages.ids.entry(entry.id).or_default().push(i);
                if let Some(key) = &entry.key {
                    pages.keys.entry(key.clone()).or_default().push(i);
                }
            }
            pages
        });
        let find = |maps: &DuplicateIndex| {
            match reference {
                content::Reference::Id(id) => maps.ids.get(id),
                content::Reference::Key(key) => maps.keys.get(key),
            }
            .and_then(|list| list.last().copied())
        };
        if let Some(at) = find(pages) {
            return content::builtin::entries().get(at);
        }
        self.notes[find(self.duplicate_index())?].entry.as_ref()
    }

    pub(super) fn recheck(&mut self, at: usize) {
        #[cfg(test)]
        VALIDATED.set(VALIDATED.get() + 1);
        let note = &self.notes[at];
        let mut report = content::Report::default();
        if let Some(entry) = &note.entry {
            let maps = self.duplicate_index();
            let later_id = maps
                .ids
                .get(&entry.id)
                .and_then(|v| v.first())
                .is_some_and(|&first| first < at);
            let later_key = entry
                .key
                .as_ref()
                .and_then(|key| maps.keys.get(key))
                .and_then(|v| v.first())
                .is_some_and(|&first| first < at);
            content::validate_identity(entry, later_id, later_key, &mut report);
            content::validate_contents(&[entry], |r| self.definition(r), &mut report);
        }
        let diagnostics = report
            .errors
            .into_iter()
            .chain(report.warnings)
            .map(|d| self.note_problem(note, &d.message))
            .collect();
        self.set_problems(at, diagnostics);
    }

    fn set_problems(&mut self, at: usize, mut diagnostics: Vec<Diagnostic>) {
        let note = &self.notes[at];
        if let Some(error) = &note.error {
            let mut diagnostic = self.note_problem(note, error);
            if note.fault.is_none()
                && !note.manifest_gone
                && let (Some(words), Some(_)) =
                    crate::content_workspace::repair_problem(&note.path, &note.text)
            {
                diagnostic.correction = Some(format!("{}: {words}", self.file_label(note)));
            }
            diagnostics.push(diagnostic);
        }
        if note.owner.editable() {
            if let Some(entry) = &note.entry {
                for flag in &entry.flags {
                    diagnostics.push(self.note_problem(note, &flag.message));
                }
                let faults = crate::roll_table::fault_count(&entry.body);
                if faults > 0 {
                    diagnostics.push(
                        self.note_problem(
                            note,
                            &design::count(faults, "table fault", "table faults"),
                        ),
                    );
                }
            }
            if let Some(entry) = &note.entry
                && let Some((old, _)) = presentation::heading_fix(&note.text, entry)
            {
                diagnostics.push(self.note_problem(
                    note,
                    &format!(
                        "The first heading says {old}, but the name is {}.",
                        entry.name
                    ),
                ));
            }
        }
        let file = Self::file_key(note);
        if diagnostics.is_empty() {
            self.diagnostics.0.remove(&(at + 1));
            self.problem_files.remove(&file);
        } else {
            self.problem_files.insert(file.clone());
            self.diagnostics.0.insert(at + 1, diagnostics);
        }
        self.link_faults_only.remove(&file);
        let Some(problems) = self.diagnostics.0.get(&(at + 1)) else {
            return;
        };
        let Some(entry) = note.entry.as_ref().filter(|_| note.owner.editable()) else {
            return;
        };
        let content::Requirements::Known(references) = content::required_references(entry) else {
            return;
        };
        let missing: Vec<_> = references
            .into_iter()
            .filter(|r| self.definition(r).is_none())
            .collect();
        if problems.len() == missing.len() {
            let links: std::collections::HashSet<_> =
                crate::world::links_in(&entry.body).into_iter().collect();
            if missing
                .iter()
                .all(|r| links.contains(&r.to_string().to_lowercase()))
            {
                self.link_faults_only.insert(file);
            }
        }
    }
}
