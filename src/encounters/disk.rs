//! The same disk comparison for encounter, group and creature drafts.
#![warn(deprecated)] // Its parent allows old message functions; this file uses none.
use crate::state_context::StateContext;
use crate::{
    design::{self, outcome::Sentence},
    library::note_path,
};
use std::{collections::HashMap, fs, path::Path};
use uuid::Uuid;

/// The files claiming each id at Save. Use the fresh campaign read, before the catalogue
/// excludes duplicates. A malformed note can still name the id of a sync copy.
pub(super) struct Files<'a> {
    root: &'a Path,
    paths: HashMap<Uuid, Vec<&'a str>>,
}

impl<'a> Files<'a> {
    pub(super) fn for_save(root: &'a Path, snapshot: &'a super::Snapshot) -> Result<Self, String> {
        let folder = snapshot
            .catalogue
            .campaign_files
            .as_deref()
            .ok_or("Read the campaign before saving.")?;
        Ok(Self::new(root, folder))
    }

    pub(super) fn new(root: &'a Path, folder: &'a splat::content::Folder) -> Self {
        let mut paths = HashMap::<Uuid, Vec<&str>>::new();
        for entry in &folder.entries {
            paths.entry(entry.id).or_default().push(&entry.path);
        }
        for error in &folder.errors {
            if let Some(id) = folder
                .text(&error.path)
                .and_then(crate::content_workspace::note_id)
            {
                paths.entry(id).or_default().push(&error.path);
            }
        }
        Self { root, paths }
    }

    pub(super) fn claiming(&self, id: Uuid) -> &[&'a str] {
        self.paths.get(&id).map_or(&[], Vec::as_slice)
    }

    pub(super) fn other_paths(&self, id: Uuid, path: &str) -> impl Iterator<Item = &'a str> {
        self.claiming(id)
            .iter()
            .copied()
            .filter(move |other| *other != path)
    }
}

#[derive(Clone, Default)]
pub(super) struct Recovery {
    pub change: Option<Change>,
    copies_accepted: Vec<String>,
}

#[derive(Clone)]
pub(super) struct Change {
    pub path: String,
    pub text: Option<String>,
    pub copies: Vec<String>,
}

/// The result after `Remove <noun> and lose draft`, as Library says it (FF7).
pub(super) fn removed_with_draft(name: &str) -> String {
    format!("{name} removed. Its draft was discarded.")
}

/// The one sentence for a draft whose file changed on disk. It names the thing by its name, never
/// the file (R10): `Bridge Ambush changed on disk.` Only a draft with no name yet says
/// `This <what>`.
pub(super) fn changed_on_disk(what: &str, name: &str) -> Sentence {
    let name = name.trim();
    if name.is_empty() {
        crate::sentence!(
            "This {} changed on disk. Your draft is safe until you choose.",
            what
        )
    } else {
        crate::sentence!(
            "{} changed on disk. Your draft is safe until you choose.",
            name
        )
    }
}

/// A draft's disk conflict, as data for the GPUI page.
#[derive(Clone, Debug, PartialEq)]
pub struct DiskView {
    /// The facts before the last one (another file claims this identity).
    pub facts: Vec<String>,
    /// The last fact: the choices follow its words.
    pub last: String,
    /// Reloading a group inside an encounter replaces it in place.
    pub reload_loses_draft: bool,
    /// The choice that keeps the draft.
    pub keep: String,
    /// Reload the file or remove the draft when the file is gone.
    pub lose: String,
    /// What differs, part by part, in the DM's words.
    pub differences: Vec<(String, String)>,
    /// The draft's text, as Overwrite would save it.
    pub draft: String,
    /// The file's text now, and its path; none when the file is gone.
    pub disk: Option<(String, String)>,
}

impl Recovery {
    /// Apply an encounter or group's edited fields to the source the disk comparison shows.
    pub(super) fn draft_text(
        &self,
        source: &str,
        prose: Option<&str>,
        name: &str,
        setup_key: &str,
        setup: &impl serde::Serialize,
    ) -> Result<String, String> {
        let source = self
            .change
            .as_ref()
            .and_then(|change| change.text.as_deref())
            .unwrap_or(source);
        let revised = prose
            .map(|words| splat::content::list_formats::with_prose(source, words))
            .transpose()?;
        splat::content::formats::patch_model(
            revised.as_deref().unwrap_or(source),
            &[
                ("splat_name", Some(name.into())),
                (
                    setup_key,
                    Some(serde_yaml_ng::to_value(setup).map_err(|e| e.to_string())?),
                ),
            ],
        )
    }

    /// `what` names the draft's kind in the DM's words: `encounter`, `group` or `creature`;
    /// `name` is the draft's name.
    pub fn check(
        &mut self,
        files: &Files<'_>,
        path: &mut String,
        baseline: Option<&str>,
        (what, name): (&str, &str),
    ) -> Result<(), String> {
        let Some(baseline) = baseline else {
            return Ok(());
        };
        let id = crate::content_workspace::note_id(baseline);
        let mut current = read(files.root, path)?;
        // A sync can put a different note at this path. Its bytes must never
        // become this draft's baseline through Overwrite.
        if let Some(text) = &current
            && text != baseline
            && splat::content::file_id(text).whole() != id
        {
            self.change = None;
            return Err(format!(
                "Splat cannot identify {path} as this {what}. Check the file before saving."
            ));
        }
        let mut copies: Vec<_> = id
            .into_iter()
            .flat_map(|id| files.other_paths(id, path))
            .map(str::to_owned)
            .collect();
        if current.is_none()
            && let [moved] = copies.as_slice()
        {
            current = read(files.root, moved)?;
            if current
                .as_deref()
                .and_then(|text| splat::content::file_id(text).whole())
                != id
            {
                self.change = None;
                return Err(format!("{moved} changed. Try saving again."));
            }
            path.clone_from(moved);
            copies.clear();
        }
        if current.as_deref() != Some(baseline)
            || (!copies.is_empty() && copies != self.copies_accepted)
        {
            self.change = Some(Change {
                path: path.clone(),
                text: current,
                copies,
            });
            return Err(changed_on_disk(what, name).to_string());
        }
        self.change = None;
        Ok(())
    }

    /// The draft's file is gone from the disk: the destructive choice removes the draft's
    /// object and loses the draft (FF7's words), and its result offers `Undo remove`.
    pub fn file_gone(&self) -> bool {
        self.change
            .as_ref()
            .is_some_and(|change| change.text.is_none())
    }

    pub fn accept(&mut self) -> Option<Change> {
        let change = self.change.take()?;
        self.copies_accepted.clone_from(&change.copies);
        Some(change)
    }

    /// The conflict as data (`show`'s facts, choices and comparison), while there is one.
    pub fn view(&self, draft: &str, (what, name): (&str, &str)) -> Option<DiskView> {
        let change = self.change.as_ref()?;
        let mut facts = vec![changed_on_disk(what, name).to_string()];
        facts.extend(change.copies.iter().map(|path| {
            crate::sentence!(
                "Another file claims to be this {}: {}. Both files stay.",
                what,
                path
            )
            .to_string()
        }));
        let last = facts.pop()?;
        Some(DiskView {
            facts,
            last,
            reload_loses_draft: false,
            keep: if change.text.is_some() {
                crate::design::OVERWRITE_DRAFT
            } else {
                "Save my draft again"
            }
            .to_owned(),
            lose: if change.text.is_some() {
                crate::design::RELOAD_DRAFT.to_owned()
            } else {
                format!("Remove {what} and lose draft")
            },
            differences: change
                .text
                .as_deref()
                .map(|text| differences(draft, text))
                .unwrap_or_default(),
            draft: draft.to_owned(),
            disk: change.text.clone().map(|text| (change.path.clone(), text)),
        })
    }
}

/// What differs between the draft and the file, one part at a time, as a label and the DM's
/// words: a property, the notes (every line outside a table), and each table by its heading. A
/// table whose rows name the same things in another form says so.
pub(super) fn differences(draft: &str, disk: &str) -> Vec<(String, String)> {
    let (mine, theirs) = (Note::of(draft), Note::of(disk));
    let row_key = row_keys([draft, disk]);
    let mut lines = Vec::new();
    let keys: std::collections::BTreeSet<_> = mine
        .properties
        .keys()
        .chain(theirs.properties.keys())
        .collect();
    for key in keys {
        let (a, b) = (mine.properties.get(key), theirs.properties.get(key));
        if a == b {
            continue;
        }
        let shown = |value: Option<&String>| {
            value.map_or_else(|| "nothing".to_owned(), |value| format!("“{value}”"))
        };
        lines.push((
            property_label(key),
            format!("your draft says {}; the file says {}.", shown(a), shown(b)),
        ));
    }
    let notes = note_changes(&mine.notes, &theirs.notes);
    if !notes.is_empty() {
        lines.push(("Notes".into(), notes.join("; ")));
    }
    let headings: Vec<_> = mine
        .tables
        .iter()
        .chain(&theirs.tables)
        .map(|(heading, _)| heading.clone())
        .fold(Vec::new(), |mut all, heading| {
            if !all.contains(&heading) {
                all.push(heading);
            }
            all
        });
    for heading in headings {
        let rows = |note: &Note| {
            note.tables
                .iter()
                .find(|(name, _)| *name == heading)
                .map(|(_, rows)| rows.clone())
                .unwrap_or_default()
        };
        let (a, b) = (rows(&mine), rows(&theirs));
        if a == b {
            continue;
        }
        let words = if a
            .iter()
            .map(|row| row_key(row))
            .eq(b.iter().map(|row| row_key(row)))
        {
            if b.len() == 1 {
                "the file names the same row in another form.".to_owned()
            } else {
                format!("the file names the same {} rows in another form.", b.len())
            }
        } else if a.len() != b.len() {
            format!(
                "your draft has {}; the file has {}.",
                design::count(a.len(), "row", "rows"),
                b.len()
            )
        } else {
            let differ = a
                .iter()
                .zip(&b)
                .filter(|(a, b)| row_key(a) != row_key(b))
                .count();
            if differ == 1 {
                "1 row differs.".to_owned()
            } else {
                format!("{differ} rows differ.")
            }
        };
        lines.push((heading, words));
    }
    lines
}

/// A note in parts: its properties, the lines outside tables, and each table's rows.
struct Note {
    properties: std::collections::BTreeMap<String, String>,
    notes: Vec<String>,
    tables: Vec<(String, Vec<String>)>,
}

impl Note {
    fn of(text: &str) -> Self {
        let text = text.replace("\r\n", "\n");
        let (front, body) = text
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .unwrap_or(("", text.as_str()));
        let properties = serde_yaml_ng::from_str::<serde_yaml_ng::Mapping>(front)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(key, value)| {
                let shown = match value {
                    serde_yaml_ng::Value::String(text) => text,
                    serde_yaml_ng::Value::Number(number) => number.to_string(),
                    serde_yaml_ng::Value::Bool(flag) => flag.to_string(),
                    other => serde_yaml_ng::to_string(&other).ok()?.trim().to_owned(),
                };
                Some((key.as_str()?.to_owned(), shown))
            })
            .collect();
        let mut notes = Vec::new();
        let mut tables: Vec<(String, Vec<String>)> = Vec::new();
        let mut heading = String::new();
        let mut in_table = false;
        for line in body.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix("## ") {
                heading = name.trim().to_owned();
                in_table = false;
            } else if line.starts_with('|') {
                // The first two lines of a table are its header and separator.
                if !in_table {
                    in_table = true;
                    tables.push((heading.clone(), vec![line.to_owned()]));
                } else if let Some((_, rows)) = tables.last_mut() {
                    rows.push(line.to_owned());
                }
            } else {
                in_table = false;
                if !line.is_empty() && !line.starts_with('#') {
                    notes.push(line.to_owned());
                }
            }
        }
        for (_, rows) in &mut tables {
            rows.drain(..rows.len().min(2));
        }
        Self {
            properties,
            notes,
            tables,
        }
    }
}

/// `splat_name` → `Name`.
fn property_label(key: &str) -> String {
    let words = key.strip_prefix("splat_").unwrap_or(key).replace('_', " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The source viewer keeps both spellings visible. Only complete reference cells
/// are interchangeable. A UUID embedded in a note must never hide an edit to it.
impl DiskView {
    pub fn compare(text: [&str; 2]) -> design::Aligned {
        let row_key = row_keys(text);
        design::Aligned::by_line(text, |line| {
            if line.starts_with('|') && line.ends_with('|') {
                format!("|{}|", row_key(line).join(" | "))
            } else {
                line.to_owned()
            }
        })
    }
}

/// The writer gives a named campaign or package link a backup id
/// (`list_formats::write_resolved`). Only a complete link may use it.
fn reference_id(words: &str) -> Option<Uuid> {
    let (link, backup) = words.split_once(" %% splat id=")?;
    if let Some(target) = link.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
        if target.is_empty() || target.contains("]]") {
            return None;
        }
    } else {
        let (label, key) = link.strip_prefix('[')?.split_once("](splat:")?;
        if label.contains(']') || !splat::content::resource_key(key.strip_suffix(')')?) {
            return None;
        }
    }
    Uuid::parse_str(backup.strip_suffix(" %%")?).ok()
}

/// A hand edit can retarget a readable link and leave the backup id alone.
/// Compare alternate spellings only while both texts agree on one readable link.
fn row_keys(text: [&str; 2]) -> impl Fn(&str) -> Vec<String> {
    fn cells(row: &str) -> impl Iterator<Item = &str> {
        // The inner delimiters can stand for empty cells.
        let row = row.strip_prefix('|').unwrap_or(row);
        row.strip_suffix('|')
            .unwrap_or(row)
            .split(" | ")
            .map(str::trim)
    }
    let mut links = HashMap::new();
    for words in text
        .into_iter()
        .flat_map(str::lines)
        .filter(|line| line.starts_with('|') && line.ends_with('|'))
        .flat_map(cells)
    {
        if let Some(id) = reference_id(words) {
            let shown = links.entry(id).or_insert(Some(words));
            if *shown != Some(words) {
                *shown = None;
            }
        }
    }
    move |row| {
        cells(row)
            .map(|words| match reference_id(words) {
                Some(id) if links.get(&id) == Some(&Some(words)) => format!("[[{id}]]"),
                _ => words.to_owned(),
            })
            .collect()
    }
}

/// What each side adds to the notes. A line that the other side has the start of adds only
/// its end.
fn note_changes(mine: &[String], theirs: &[String]) -> Vec<String> {
    let mut only_theirs: Vec<&String> = theirs.iter().filter(|line| !mine.contains(line)).collect();
    let mut changes = Vec::new();
    for line in mine.iter().filter(|line| !theirs.contains(line)) {
        if let Some(at) = only_theirs
            .iter()
            .position(|other| line.starts_with(other.as_str()) || other.starts_with(line.as_str()))
        {
            let other = only_theirs.remove(at);
            if line.len() >= other.len() {
                changes.push(format!("your draft adds “{}”", line[other.len()..].trim()));
            } else {
                changes.push(format!("the file adds “{}”", other[line.len()..].trim()));
            }
        } else {
            changes.push(format!("your draft adds “{line}”"));
        }
    }
    for line in only_theirs {
        changes.push(format!("the file adds “{line}”"));
    }
    changes
}

pub(super) fn read(root: &Path, path: &str) -> Result<Option<String>, String> {
    match fs::read_to_string(note_path(root, path)?) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(splat_content::file_fault::FileFault::read(path, &error).message()),
    }
}

/// Resolve references in the draft for both the disk comparison and the write.
pub(super) fn write_text(text: String, snapshot: &super::Snapshot) -> Result<String, String> {
    splat::content::list_formats::write_resolved(&text, snapshot.catalogue.links())
}

impl super::Encounters {
    /// The encounter editor's disk conflict: its own, else the first of its groups' (the
    /// editor shows it in its place, `encounter_disk_view`).
    pub fn encounter_disk(&self) -> Option<DiskView> {
        let snapshot = self.snapshot.as_ref()?;
        let draft = self.draft.as_ref()?;
        if draft.recovery.change.is_none() {
            let group = draft.groups.iter().find(|group| group.has_disk_change())?;
            let mut view = group.disk_view(snapshot)?;
            view.reload_loses_draft = view.disk.is_some();
            return Some(view);
        }
        draft.recovery.view(
            &draft.write_text(snapshot).unwrap_or_default(),
            ("encounter", &draft.name),
        )
    }

    /// The DM's choice in the encounter editor's disk conflict: `Keep` overwrites with the
    /// draft, else the draft goes (with Undo) and the file's text comes back.
    pub fn encounter_disk_choice(
        &mut self,
        ctx: &StateContext,
        campaign: &crate::persistence::Campaign,
        modules: &[crate::persistence::Module],
        choice: crate::design::DraftChoice,
    ) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if draft.recovery.change.is_none() {
            let Some(index) = draft
                .groups
                .iter()
                .position(|group| group.has_disk_change())
            else {
                return;
            };
            if choice == crate::design::DraftChoice::Keep {
                if draft.groups[index].accept_disk_change() {
                    self.save_draft(ctx, campaign, modules);
                }
                return;
            }
            match draft.groups[index].reload(&campaign.path, self.snapshot.as_ref()) {
                Ok(reopened) => {
                    // FF7: the group's file is gone. It leaves this encounter's draft, and
                    // Undo remove puts it back at its place with its draft.
                    if let Some(group) = reopened {
                        draft.groups[index] = group;
                    } else {
                        let group = draft.groups.remove(index);
                        if draft.add_to.as_deref() == Some(group.path()) {
                            draft.add_to = None;
                        }
                        draft.new_results.push(super::RowDid::Group {
                            key: group.results_key(),
                            name: group.name(),
                            did: super::GroupDid::Removed {
                                index,
                                group: Box::new(group),
                            },
                        });
                    }
                    self.error = None;
                }
                Err(error) => self.fail(error),
            }
            return;
        }
        if choice == crate::design::DraftChoice::Keep {
            if let Some(change) = draft.recovery.accept() {
                draft.path = change.path;
                draft.baseline = change.text.clone();
                if let Some(text) = change.text {
                    draft.source = text;
                }
                self.save_draft(ctx, campaign, modules);
            }
        } else {
            let path = draft.path.clone();
            let old = self.draft.take();
            self.draft = super::Draft::open(&campaign.path, &path).ok();
            if let Some(mine) = old {
                self.keep_discard(super::Discarded::Encounter(Box::new(mine)));
            }
            self.error = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iter_23_b_fb1_differences_name_each_part_in_the_dms_words() {
        let id = "1fd24d90-202f-80d7-94e3-2efade3bde0b";
        let draft = format!(
            "---\nsplat_schema: 2\nsplat_name: Bridge Ambush\n---\n\nWolves hold the bank. Ash on the water.\n\n## Roster\n\n| Side | Creature | Note |\n| --- | --- | --- |\n| party | [[Characters/Brannoch\\|Brannoch]] %% splat id={id} %% | %% splat slot=a %% |\n"
        );
        let disk = format!(
            "---\nsplat_schema: 2\nsplat_name: Bridge Ambush\n---\n\nWolves hold the bank.\n\n## Roster\n\n| Side | Creature | Note |\n| --- | --- | --- |\n| party | [[{id}]] | %% splat slot=a %% |\n\nWritten outside Splat.\n"
        );
        assert_eq!(
            differences(&draft, &disk),
            [
                (
                    "Notes".to_owned(),
                    "your draft adds “Ash on the water.”; the file adds “Written outside Splat.”"
                        .to_owned()
                ),
                (
                    "Roster".to_owned(),
                    "the file names the same row in another form.".to_owned()
                ),
            ]
        );
        let same = DiskView::compare([
            draft.lines().last().unwrap(),
            disk.lines()
                .find(|line| line.starts_with("| party"))
                .unwrap(),
        ]);
        assert_eq!(
            same.changed, 0,
            "another spelling of the same reference has no mark"
        );
        assert!(!same.rows[0].differs && same.groups.is_empty());
        assert_ne!(
            same.rows[0].sides[0], same.rows[0].sides[1],
            "both source spellings remain visible"
        );
        let changed = draft.replace("Characters/Brannoch", "Characters/Iselle");
        assert_eq!(
            DiskView::compare([&draft, &changed]).changed,
            1,
            "a different target with the old backup id is still a change"
        );
        let note = format!("| note {id} before |");
        assert_eq!(
            DiskView::compare([&note, &note.replace("before", "after")]).changed,
            1
        );
        let table = "## Hazards\n| Trigger | Effect |\n| --- | --- |\n| Poison ||";
        let moved = table.replace("| Poison ||", "|| Poison |");
        assert_eq!(
            DiskView::compare([table, &moved]).changed,
            1,
            "moving a value across an empty cell changes the line"
        );
        assert_eq!(
            differences(table, &moved),
            [("Hazards".to_owned(), "1 row differs.".to_owned())]
        );
        // Another creature in the row, another name: each is its own line.
        let other = disk
            .replace(id, "c976a55c-1ca2-8dfc-888f-9d7a28d8a5d0")
            .replace("splat_name: Bridge Ambush", "splat_name: Ford Ambush");
        let lines = differences(&draft, &other);
        assert!(lines.contains(&(
            "Name".to_owned(),
            "your draft says “Bridge Ambush”; the file says “Ford Ambush”.".to_owned()
        )));
        assert!(lines.contains(&("Roster".to_owned(), "1 row differs.".to_owned())));
        // The same text: nothing to say.
        assert!(differences(&draft, &draft).is_empty());
    }
}
