//! A draft whose file changed on disk, for encounter, group and creature.

use super::*;
use splat_content_ui::note_draft::comparison::Aligned;

/// The notes of the campaign by identity, those that do not parse too.
pub(super) struct Files<'a> {
    root: &'a Path,
    paths: &'a HashMap<Uuid, Vec<String>>,
    pub links: &'a content::formats::Readable,
}

impl<'a> Files<'a> {
    pub fn new(root: &'a Path, snapshot: &'a Snapshot) -> Result<Self, String> {
        let folder = snapshot.catalogue.campaign_files.as_deref();
        let folder = folder.ok_or("Read the campaign before saving.")?;
        let paths = snapshot.claims.get_or_init(|| {
            let mut paths = HashMap::<Uuid, Vec<String>>::new();
            for entry in &folder.entries {
                paths.entry(entry.id).or_default().push(entry.path.clone());
            }
            for error in &folder.errors {
                let id = folder.text(&error.path).and_then(note_id);
                if let Some(id) = id {
                    paths.entry(id).or_default().push(error.path.clone());
                }
            }
            paths
        });
        Ok(Self {
            root,
            paths,
            links: &snapshot.group_links,
        })
    }

    pub fn claiming(&self, id: Uuid) -> &[String] {
        self.paths.get(&id).map_or(&[], Vec::as_slice)
    }
}

impl Encounters {
    /// Every disk choice checks the files and their current owners together.
    pub(super) fn review_files(&mut self) -> Result<(&mut Open, Files<'_>), String> {
        self.read_now()?;
        let root = &self.active.as_ref().ok_or(STILL_READING)?.path;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        Ok((&mut self.open, Files::new(root, snapshot)?))
    }
}

pub(super) fn read(root: &Path, path: &str) -> Result<Option<String>, String> {
    use splat_content::file_fault::{FileFault, if_there};
    let read = if_there(fs::read_to_string(note_path(root, path)?));
    read.map_err(|error| FileFault::read(path, &error).message())
}

#[derive(Clone, Default)]
pub(super) struct Conflict {
    pub change: Option<Change>,
    /// The last check could not read the file as the note of the draft.
    unread: bool,
    copies_accepted: Vec<String>,
}

/// What the save met on disk instead of the draft's file.
#[derive(Clone, PartialEq)]
pub(super) struct Change {
    pub path: String,
    pub text: Option<String>,
    copies: Vec<String>,
}

impl Conflict {
    pub fn file_gone(&self) -> bool {
        self.change
            .as_ref()
            .is_some_and(|change| change.text.is_none())
    }

    /// Whether the file was not as the draft read it, at the last check.
    pub fn differs(&self) -> bool {
        self.change.is_some() || self.unread
    }

    /// Whether the file still holds the bytes of the draft. Follows a file that moved.
    pub fn check(
        &mut self,
        files: &Files<'_>,
        path: &mut String,
        baseline: Option<&str>,
        (what, name): (&str, &str),
    ) -> Result<(), String> {
        if let Some(baseline) = baseline {
            self.observe(files, path, baseline, what)?;
            if self.change.is_some() {
                return Err(changed_on_disk(what, name));
            }
        }
        Ok(())
    }

    /// A change blocks a write. Restoring a draft only needs to show the change.
    pub fn observe(
        &mut self,
        files: &Files<'_>,
        path: &mut String,
        baseline: &str,
        what: &str,
    ) -> Result<(), String> {
        self.change = None;
        let read = Self::read_change(files, path, note_id(baseline), what);
        self.unread = read.is_err();
        let change = read?;
        path.clone_from(&change.path);
        let copied = !change.copies.is_empty() && change.copies != self.copies_accepted;
        if change.text.as_deref() == Some(baseline) && !copied {
            return Ok(());
        }
        self.change = Some(change);
        Ok(())
    }

    fn read_change(
        files: &Files<'_>,
        path: &str,
        id: Option<Uuid>,
        what: &str,
    ) -> Result<Change, String> {
        let mut path = path.to_owned();
        let holds = |text: &str| content::file_id(text).whole() == id;
        let mut text = read(files.root, &path)?;
        if text.as_ref().is_some_and(|text| !holds(text)) {
            return Err(format!(
                "Splat cannot identify {path} as this {what}. Check the file before saving."
            ));
        }
        let claims = id.map_or(&[][..], |id| files.claiming(id));
        let mut copies: Vec<_> = claims
            .iter()
            .filter(|other| **other != path)
            .cloned()
            .collect();
        if text.is_none()
            && let [moved] = copies.as_slice()
        {
            text = read(files.root, moved)?;
            if !text.as_deref().is_some_and(holds) {
                return Err(format!("{moved} changed. Try saving again."));
            }
            path.clone_from(moved);
            copies.clear();
        }
        Ok(Change { path, text, copies })
    }

    /// Confirmation covers only the version and copies shown, including a missing file.
    pub fn confirmed(
        &mut self,
        files: &Files<'_>,
        path: &mut String,
        id: Uuid,
        what: &str,
    ) -> Result<Change, String> {
        let shown = self.change.as_ref().ok_or("Check the file first.")?;
        let current = Self::read_change(files, &shown.path, Some(id), what)?;
        if &current != shown {
            path.clone_from(&current.path);
            self.change = Some(current);
            return Err(format!(
                "{path} changed again. Check the file and choose again."
            ));
        }
        Ok(current)
    }

    pub fn accept(&mut self) -> Option<Change> {
        let change = self.change.take()?;
        self.copies_accepted.clone_from(&change.copies);
        Some(change)
    }

    pub fn view(
        &self,
        (what, name): (&str, &str),
        source: impl FnOnce() -> Result<String, String>,
        fields: impl FnOnce() -> String,
    ) -> Option<DiskView> {
        let change = self.change.as_ref()?;
        let copies = change
            .copies
            .iter()
            .map(|path| format!("Another file claims to be this {what}: {path}. Both files stay."));
        let (mut keep, lose) = match &change.text {
            Some(_) => (design::OVERWRITE_DRAFT, design::RELOAD_DRAFT.to_owned()),
            None => (
                "Save my draft again",
                format!("Remove {what} and lose draft"),
            ),
        };
        let text = change.text.as_deref();
        let (draft, differences) = match source() {
            Ok(draft) => {
                let rows = text.map_or_else(Vec::new, |text| differences(&draft, text));
                (draft, Ok(rows))
            }
            Err(why) => {
                keep = "Edit my draft";
                (fields(), Err(why))
            }
        };
        Some(DiskView {
            effect: None,
            error: None,
            facts: std::iter::once(changed_on_disk(what, name))
                .chain(copies)
                .collect(),
            keep,
            lose,
            differences,
            draft,
            unfinished: String::new(),
            disk: text.map(|text| (change.path.clone(), text.to_owned())),
        })
    }
}

fn changed_on_disk(what: &str, name: &str) -> String {
    let name = match name.trim() {
        "" => format!("This {what}"),
        name => name.to_owned(),
    };
    format!("{name} changed on disk. Your draft is safe until you choose.")
}

const RECOVERY: &str = "Recovery text from Splat, not a note. Use the fields at the end. \
     The text before them does not have these words.";

/// A conflict as the page shows it: what happened, the two choices, what differs.
#[derive(Clone, Debug, PartialEq)]
pub struct DiskView {
    pub effect: Option<String>,
    pub error: Option<String>,
    pub facts: Vec<String>,
    pub keep: &'static str,
    pub lose: String,
    /// Only a complete note can be compared. Otherwise the copy holds the form itself.
    pub differences: Result<Vec<(String, String)>, String>,
    pub draft: String,
    // These words belong on the clipboard, outside the source comparison and the file.
    pub(super) unfinished: String,
    pub disk: Option<(String, String)>,
}

impl DiskView {
    pub(super) fn with_error(mut self, why: Option<&str>) -> Self {
        self.error = why
            .filter(|why| !self.facts.iter().any(|fact| fact == why))
            .map(str::to_owned);
        self
    }

    /// The draft for the clipboard. With unfinished fields, the first line stands before the
    /// properties, so nothing reads the copy as a note with old values.
    pub fn copy_text(&self) -> String {
        if self.unfinished.is_empty() {
            return self.draft.clone();
        }
        format!("{RECOVERY}\n\n{}{}", self.draft, self.unfinished)
    }

    /// The two files side by side. Rows that name one creature in two forms match.
    pub fn compare(text: [&str; 2]) -> Aligned {
        let row_key = row_keys(text);
        Aligned::note_by_line(text, |line| {
            if line.starts_with('|') && line.ends_with('|') {
                format!("|{}|", row_key(line).join(" | "))
            } else {
                line.to_owned()
            }
        })
    }
}

type Lines = Vec<String>;

/// A note's properties, words and tables, each table under its heading.
fn parts(text: &str) -> (BTreeMap<String, String>, Lines, Vec<(String, Lines)>) {
    let text = splat_content::normalise_line_endings(text);
    let front = splat_content::properties_yaml(&text).unwrap_or_default();
    let body = splat_content::split_note(&text).map_or(&*text, |(_, body)| body);
    let shown = |value: Value| match value {
        Value::String(text) => text,
        other => splat::content::yaml::words(&other)
            .unwrap_or_default()
            .trim()
            .to_owned(),
    };
    let properties = serde_yaml_ng::from_str::<Mapping>(front.trim_matches('-'))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(key, value)| Some((key.as_str()?.to_owned(), shown(value))))
        .collect();
    let mut notes = Vec::new();
    let mut tables: Vec<(String, Lines)> = Vec::new();
    let (mut heading, mut in_table) = ("", false);
    for line in body.lines().map(str::trim) {
        let table = line.starts_with('|');
        if let Some(name) = line.strip_prefix("## ") {
            heading = name.trim();
        } else if table && !in_table {
            tables.push((heading.to_owned(), Vec::new()));
        }
        if table {
            tables.last_mut().expect("a table").1.push(line.to_owned());
        } else if !line.is_empty() && !line.starts_with('#') {
            notes.push(line.to_owned());
        }
        in_table = table;
    }
    for (_, rows) in &mut tables {
        rows.drain(..rows.len().min(2));
    }
    (properties, notes, tables)
}

pub(super) fn differences(draft: &str, disk: &str) -> Vec<(String, String)> {
    let row_key = row_keys([draft, disk]);
    let ((mine, my_notes, my_tables), (theirs, their_notes, their_tables)) =
        (parts(draft), parts(disk));
    let mut lines = Vec::new();
    let shown = |value: Option<&String>| {
        value.map_or_else(|| "nothing".to_owned(), |value| format!("“{value}”"))
    };
    let keys: BTreeSet<_> = mine.keys().chain(theirs.keys()).collect();
    for key in keys {
        let (a, b) = (mine.get(key), theirs.get(key));
        if a != b {
            let label = key.strip_prefix("splat_").unwrap_or(key);
            lines.push((
                design::reader::human_label(label),
                format!("your draft says {}; the file says {}.", shown(a), shown(b)),
            ));
        }
    }
    let notes = note_changes(&my_notes, &their_notes);
    if !notes.is_empty() {
        lines.push(("Notes".into(), notes.join("; ")));
    }
    let mut seen = BTreeSet::new();
    for (heading, _) in my_tables.iter().chain(&their_tables) {
        if !seen.insert(heading) {
            continue;
        }
        let rows = |tables: &[(String, Lines)]| -> Vec<Lines> {
            let table = tables.iter().find(|(name, _)| name == heading);
            table.map_or_else(Vec::new, |(_, rows)| {
                rows.iter().map(|row| row_key(row)).collect()
            })
        };
        let (a, b) = (rows(&my_tables), rows(&their_tables));
        let differ = a.iter().zip(&b).filter(|(a, b)| a != b).count();
        let words = if a.len() != b.len() {
            let mine = design::count(a.len(), "row", "rows");
            format!("your draft has {mine}; the file has {}.", b.len())
        } else if differ > 0 {
            design::count(differ, "row differs.", "rows differ.")
        } else {
            continue;
        };
        lines.push((heading.clone(), words));
    }
    lines
}

fn note_changes(mine: &[String], theirs: &[String]) -> Vec<String> {
    let only = |lines: &[String], other: &[String], who: &str| -> Vec<String> {
        lines
            .iter()
            .filter(|line| !other.iter().any(|long| long.starts_with(line.as_str())))
            .map(|line| {
                let start = other.iter().find(|short| line.starts_with(short.as_str()));
                let added = start.map_or(line.as_str(), |short| line[short.len()..].trim());
                format!("{who} adds “{added}”")
            })
            .collect()
    };
    let mut changes = only(mine, theirs, "your draft");
    changes.extend(only(theirs, mine, "the file"));
    changes
}

/// The identity at the end of a link that Splat wrote.
fn reference_id(words: &str) -> Option<Uuid> {
    let (_, backup) = words.split_once(" %% splat id=")?;
    Uuid::parse_str(backup.strip_suffix(" %%")?).ok()
}

/// A table row as cells. A link that Splat wrote equals the bare identity it writes for a lost note.
fn row_keys(text: [&str; 2]) -> impl Fn(&str) -> Vec<String> {
    fn cells(row: &str) -> impl Iterator<Item = &str> {
        let row = row.strip_prefix('|').unwrap_or(row);
        let row = row.strip_suffix('|').unwrap_or(row);
        row.split(" | ").map(str::trim)
    }
    let mut links = HashMap::new();
    let rows = text.into_iter().flat_map(str::lines);
    for words in rows.filter(|line| line.starts_with('|')).flat_map(cells) {
        if let Some(id) = reference_id(words) {
            links.entry(id).or_insert_with(|| words.to_owned());
        }
    }
    move |row| {
        let key = |words: &str| match reference_id(words) {
            Some(id) if links.get(&id).is_some_and(|link| link == words) => {
                format!("[[{id}]]")
            }
            _ => words.to_owned(),
        };
        cells(row).map(key).collect()
    }
}
