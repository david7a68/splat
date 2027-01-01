use super::EntitySnapshot;
use super::campaign_package::{self, Destinations};
use super::disk::{Saving, Undone, saving};
pub(super) use crate::content::generated::{PERSONAL_NOTES, parts, stamped};
use crate::content::{Entry, file_id};
use splat_campaign::file_batch::Print;
use std::collections::BTreeSet;
use std::{
    fmt, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// A file with the DM's own edits, at the version that Splat read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    pub path: PathBuf,
    pub print: Print,
}
impl Edited {
    /// A Replace goes on only while the edited files are the ones that the DM saw, each at that
    /// version. One that changed back or went away is another question too.
    pub fn all_shown(files: &[Self], shown: &[Self]) -> bool {
        files == shown
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CampaignCopyError {
    /// Every edited file of the sheet. Nothing was written.
    Conflict(Vec<Edited>),
    Failed(String),
}
impl fmt::Display for CampaignCopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict(files) => {
                let paths = files.iter().map(|file| file.path.display().to_string());
                let paths = paths.collect::<Vec<_>>().join(", ");
                let (have, them) = match files.len() {
                    1 => ("copy has", "it"),
                    _ => ("copies have", "them"),
                };
                write!(
                    f,
                    "Campaign character {have} local edits; kept unchanged: {paths}. Move {them} aside to resume generated updates."
                )
            }
            Self::Failed(message) => f.write_str(message),
        }
    }
}
impl From<String> for CampaignCopyError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}
impl From<&str> for CampaignCopyError {
    fn from(message: &str) -> Self {
        Self::Failed(message.to_owned())
    }
}
impl From<CampaignCopyError> for String {
    fn from(error: CampaignCopyError) -> Self {
        error.to_string()
    }
}
pub(super) enum Mode {
    Package(std::sync::Arc<campaign_package::PackageOwner>),
    Manifest,
    Generated(bool),
}
pub(super) struct Note {
    pub path: PathBuf,
    pub previous: Option<String>,
    pub text: String,
    pub mode: Mode,
}
impl Note {
    pub(super) fn check_packages<'a>(notes: impl Iterator<Item = &'a Self>) -> Result<(), String> {
        campaign_package::PackageOwner::check_files(notes.filter_map(|note| match &note.mode {
            Mode::Package(owner) => Some((owner.as_ref(), note.path.as_path())),
            _ => None,
        }))
    }

    pub(super) fn publish(
        &self,
        saving: &mut Saving,
    ) -> Result<splat_campaign::file_batch::Written, String> {
        let previous = self.previous.as_deref().map(str::as_bytes);
        let text = self.text.as_bytes();
        if let Mode::Package(owner) = &self.mode {
            return saving.write_shared(owner, &self.path, previous, text);
        }
        Ok(saving.write(&self.path, previous, text))
    }
}
impl EntitySnapshot {
    pub fn campaign_path(&self, campaign: &Path) -> PathBuf {
        campaign
            .join("Characters")
            .join("D&D Beyond")
            .join(super::content::character_filename(
                &self.definition.splat_name,
            ))
    }
    #[cfg(test)]
    pub fn save_campaign_copy(&self, campaign: &Path) -> Result<PathBuf, CampaignCopyError> {
        self.save_campaign_copy_to(campaign, &Destinations::default())
    }
    pub fn save_campaign_copy_to(
        &self,
        campaign: &Path,
        destinations: &Destinations,
    ) -> Result<PathBuf, CampaignCopyError> {
        self.publish(&mut saving(), campaign, destinations, &[], None)
            .map(|(path, _)| path)
    }

    fn current_campaign_path(
        &self,
        campaign: &Path,
        folder: &crate::content::Folder,
        planned: &[(PathBuf, String)],
    ) -> Result<PathBuf, CampaignCopyError> {
        let (entries, errors) = (&folder.entries, &folder.errors);
        let id = self.definition.splat_id;
        let mut paths = vec![];
        let mut required = BTreeSet::new();
        for e in entries.iter().filter(|e| e.id == id) {
            paths.push(campaign.join(&e.path));
            if paths.len() == 1 && !errors.is_empty() {
                for r in crate::content::required_references(e).or_stop()? {
                    if let crate::content::Reference::Id(id) = r {
                        required.insert(id);
                    }
                }
            }
        }
        let replacing: BTreeSet<_> = planned.iter().map(|(path, _)| path).collect();
        for error in errors {
            let path = campaign.join(&error.path);
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Some(id) = file_id(&text).named() else {
                continue;
            };
            if id == self.definition.splat_id {
                paths.push(path);
            } else if required.contains(&id) && !replacing.contains(&path) {
                return Err(format!(
                    "Check {} before refreshing this character. {}",
                    path.display(),
                    error.message
                )
                .into());
            }
        }
        match paths.len() {
            0 => {
                if let Ok(relative) = fs::read_to_string(self.path_record(campaign).path()) {
                    let path = campaign.join(relative.trim());
                    if path.exists() && !folder.other_campaigns.contains(relative.trim()) {
                        return Ok(path);
                    }
                }
                let named = self.campaign_path(campaign);
                if named.exists()
                    && fs::read_to_string(&named)
                        .ok()
                        .and_then(|text| file_id(&text).named())
                        .is_some_and(|id| id != self.definition.splat_id)
                {
                    return Ok(named.with_file_name(format!(
                        "{} {}.md",
                        named.file_stem().unwrap_or_default().to_string_lossy(),
                        &self.definition.splat_id.simple().to_string()[..8]
                    )));
                }
                Ok(named)
            }
            1 => Ok(paths.pop().unwrap()),
            _ => Err(format!(
                "Several character files share this identity: {}. Keep one before refreshing.",
                paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
            .into()),
        }
    }
    fn path_record<'a>(&self, campaign: &'a Path) -> splat_campaign::file_batch::owned::Owned<'a> {
        splat_campaign::file_batch::owned::Owned::PathRecord {
            campaign,
            sheet: self.definition.splat_id,
        }
    }
    /// The DM sees each edited file, then replaces them all.
    #[cfg(test)]
    pub fn overwrite_campaign_copy(
        &self,
        campaign: &Path,
    ) -> Result<Vec<PathBuf>, CampaignCopyError> {
        let places = Destinations::default();
        let shown = match self.save_campaign_copy_to(campaign, &places) {
            Err(CampaignCopyError::Conflict(files)) => files,
            saved => return saved.map(|_| Vec::new()),
        };
        self.overwrite_campaign_copy_to(campaign, &places, &shown)
    }
    /// Replaces the edited files in `shown`, at the versions there. When the edited files are
    /// others, it writes nothing. When none is edited now, it is an ordinary refresh. A copy of
    /// each replaced file stays beside it.
    pub fn overwrite_campaign_copy_to(
        &self,
        campaign: &Path,
        destinations: &Destinations,
        shown: &[Edited],
    ) -> Result<Vec<PathBuf>, CampaignCopyError> {
        let mut saving = saving();
        let published = self.publish(&mut saving, campaign, destinations, shown, None);
        let Err(CampaignCopyError::Failed(mut why)) = published else {
            return published.map(|(_, archived)| archived);
        };
        // A file refused its write. The first ones go back, so no kept copy is left unnamed.
        let back = saving.writes.undo(|_| None);
        if !matches!(back, Undone::Done { faults, .. } if faults.is_empty()) {
            why += " Splat could not put the first files back. Your versions are beside them, in files that end in .splat-archive.";
        }
        Err(CampaignCopyError::Failed(why))
    }
    pub(super) fn publish(
        &self,
        saving: &mut Saving,
        campaign: &Path,
        destinations: &Destinations,
        shown: &[Edited],
        shared: Option<&BTreeSet<PathBuf>>,
    ) -> Result<(PathBuf, Vec<PathBuf>), CampaignCopyError> {
        let mut archived = vec![];
        let manifest = campaign_package::Manifest::read(saving, campaign)?;
        let plan = self.plan(campaign, destinations, shown, manifest, shared)?;
        let character_path = plan.last().unwrap().path.clone();
        Note::check_packages(plan.iter())?;
        // The DM chose to replace their own edits, so the history has them before the first write.
        for n in &plan {
            if let (Mode::Generated(true), Some(previous)) = (&n.mode, &n.previous)
                && !same_but_read_time(previous, &n.text)
            {
                splat_campaign::history::keep_first(&n.path)?;
            }
        }
        for n in plan {
            if let Mode::Generated(edited) = n.mode
                && let Some(previous) = &n.previous
            {
                if same_but_read_time(previous, &n.text) {
                    continue;
                }
                if edited {
                    archived.push(archive_copy(saving, &n.path, previous)?);
                }
            }
            n.publish(saving)?.map_err(|why| why.words(&n.path))?;
        }
        let relative = character_path
            .strip_prefix(campaign)
            .map_err(|e| e.to_string())?
            .to_string_lossy();
        saving
            .owned(self.path_record(campaign), relative.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok((character_path, archived))
    }
    /// The DM agreed to replace the edited files in `shown`, at the versions there.
    pub(super) fn plan(
        &self,
        campaign: &Path,
        destinations: &Destinations,
        shown: &[Edited],
        manifest: campaign_package::Manifest,
        shared: Option<&BTreeSet<PathBuf>>,
    ) -> Result<Vec<Note>, CampaignCopyError> {
        if !campaign.is_absolute() || !campaign.is_dir() {
            return Err("Campaign folder is unavailable; character copy was not saved.".into());
        }
        let folder = destinations.campaign_folder(campaign)?;
        let routed = campaign_package::route(
            manifest,
            campaign,
            destinations,
            self.content_notes()?,
            shared,
        )?;
        let character_path = self.current_campaign_path(campaign, &folder, &routed.notes)?;
        let mut staged = routed.updates;
        let mut edits = Vec::new();
        for (path, markdown) in &routed.notes {
            let mut path = path.clone();
            if path == self.campaign_path(campaign) {
                path = character_path.clone();
            }
            let relative = path.strip_prefix(campaign).map_err(|e| e.to_string())?;
            folder.other_campaigns.check_destination(relative)?;
            let previous = splat_content::file_fault::if_there(fs::read_to_string(&path))
                .map_err(|_| format!("Could not read campaign copy: {}", path.display()))?;
            let copy = previous.as_deref().map(parts);
            let occupant = previous.as_deref().and_then(|text| file_id(text).named());
            if path == character_path && occupant.is_some_and(|id| id != self.definition.splat_id) {
                return Err(
                    "A different character already uses this file name. No file was replaced."
                        .into(),
                );
            }
            let foreign = occupant != file_id(markdown).named()
                && previous.as_deref().is_some_and(|text| {
                    occupant.is_some() || Entry::parse("note.md", text).is_err()
                });
            let edited = foreign || copy.as_ref().is_some_and(|copy| !copy.intact);
            if edited && let Some(previous) = &previous {
                let file = Edited {
                    path: path.clone(),
                    print: Print::of(previous.as_bytes()),
                };
                let agreed = shown.contains(&file);
                edits.push(file);
                if !agreed {
                    continue;
                }
            }
            let notes = copy.as_ref().and_then(|copy| copy.notes());
            let text = stamped(markdown, notes.unwrap_or(PERSONAL_NOTES));
            Entry::parse(&relative.to_string_lossy(), &text)?;
            staged.push(Note {
                path,
                previous,
                text,
                mode: Mode::Generated(edited),
            });
        }
        // The next question names every edited file, also the ones that the DM agreed to.
        if !edits.is_empty() && !Edited::all_shown(&edits, shown) {
            return Err(CampaignCopyError::Conflict(edits));
        }
        Ok(staged)
    }
}
fn same_but_read_time(previous: &str, next: &str) -> bool {
    let facts = |text: &'_ str| {
        let copy = parts(text);
        let lines: Vec<String> = copy
            .generated()
            .lines()
            .filter(|line| {
                let line = line.trim_start().trim_start_matches('>').trim_start();
                !line.starts_with("fetched_at:") && !line.starts_with("raw_fetched_at:")
            })
            .map(str::to_owned)
            .collect();
        (copy.intact, lines, copy.notes().map(str::to_owned))
    };
    previous == next || facts(previous) == facts(next)
}
pub(super) fn archive_copy(
    saving: &mut Saving,
    path: &Path,
    text: &str,
) -> Result<PathBuf, CampaignCopyError> {
    let base = path.with_extension("md.splat-archive");
    for archive in std::iter::once(base.clone())
        .chain((1u32..).map(|n| PathBuf::from(format!("{}.{n}", base.display()))))
    {
        match fs::read(&archive) {
            Ok(bytes) if bytes == text.as_bytes() => return Ok(archive),
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(splat_content::file_fault::on_read(&archive)(e).into()),
        }
        match saving.create(&archive, text.as_bytes()) {
            Ok(()) => return Ok(archive),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(splat_content::file_fault::on_write(&archive)(e).into()),
        }
    }
    Err("Could not choose an archive name.".into())
}
#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::content::generated::{MARKER, checksum};
    fn routed_notes(record: &EntitySnapshot, campaign: &Path) -> Vec<(PathBuf, String)> {
        let notes = record.content_notes().unwrap();
        campaign_package::route(
            campaign_package::Manifest::read(&campaign_package::saving(), campaign).unwrap(),
            campaign,
            &Destinations::default(),
            notes,
            None,
        )
        .unwrap()
        .notes
    }
    /// The files that Splat asks about before it replaces them.
    fn asked<T: fmt::Debug>(result: Result<T, CampaignCopyError>) -> Vec<Edited> {
        match result {
            Err(CampaignCopyError::Conflict(files)) => files,
            other => panic!("a question about the edited files: {other:?}"),
        }
    }
    fn paths(files: &[Edited]) -> Vec<&Path> {
        files.iter().map(|file| file.path.as_path()).collect()
    }
    fn dependency_path(record: &EntitySnapshot, campaign: &Path) -> PathBuf {
        routed_notes(record, campaign).remove(0).0
    }
    #[test]
    fn overwrite_replaces_edits_archives_them_and_leaves_other_notes() {
        let root = tempfile::tempdir().unwrap();
        let mut record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let dependency = dependency_path(&record, root.path());
        let annotated = fs::read_to_string(&dependency).unwrap() + "My own notes.\n";
        fs::write(&dependency, &annotated).unwrap();
        fs::write(&creature, "An unmanaged local note").unwrap();
        record.definition.splat_name = "New name".into();
        assert_eq!(
            paths(&asked(record.save_campaign_copy(root.path()))),
            [&creature]
        );
        let archive = creature.with_extension("md.splat-archive");
        assert_eq!(
            record.overwrite_campaign_copy(root.path()).unwrap(),
            std::slice::from_ref(&archive)
        );
        let replaced = fs::read_to_string(&creature).unwrap();
        assert!(replaced.contains("New name"));
        assert!(replaced.ends_with(PERSONAL_NOTES));
        assert_eq!(
            fs::read_to_string(&archive).unwrap(),
            "An unmanaged local note"
        );
        assert!(
            fs::read_to_string(&dependency)
                .unwrap()
                .ends_with("My own notes.\n")
        );
        assert!(
            !dependency.with_extension("md.splat-archive").exists(),
            "A note without edits has nothing to archive"
        );
        record.save_campaign_copy(root.path()).unwrap();
    }
    type Change<'a> = (&'a str, &'a dyn Fn(&str) -> String);
    fn crlf(text: &str) -> String {
        text.replace('\n', "\r\n")
    }
    /// A piece of another generated note, with its checksum line.
    fn pasted() -> String {
        stamped(
            "\nThe wand hums.\n",
            &format!("{PERSONAL_NOTES}Still mine.\n"),
        )
    }
    /// A saved sheet with the DM's words in its Personal notes, and the section as it is.
    fn sheet_with_notes(campaign: &Path, pasted: &str) -> (EntitySnapshot, PathBuf, String) {
        let record = super::super::tests::sample();
        let sheet = record.save_campaign_copy(campaign).unwrap();
        let mine = format!(
            "{PERSONAL_NOTES}The smith owes her.\n\n<!-- secret -->\n\nKeep this.\n{pasted}"
        );
        let written = fs::read_to_string(&sheet).unwrap();
        fs::write(&sheet, written.replace(PERSONAL_NOTES, &mine)).unwrap();
        (record, sheet, mine)
    }
    #[test]
    fn a_sheet_with_other_line_endings_refreshes_with_its_personal_notes() {
        let root = tempfile::tempdir().unwrap();
        let (mut record, sheet, mine) = sheet_with_notes(root.path(), &pasted());
        let changes: [Change; 4] = [
            ("CRLF", &crlf),
            ("a byte order mark", &|text| format!("\u{feff}{text}")),
            ("both", &|text| format!("\u{feff}{}", crlf(text))),
            ("a space after the checksum", &|text| {
                text.replacen(" -->\n\n## Personal", " --> \n\n## Personal", 1)
            }),
        ];
        for (why, change) in changes {
            let before = fs::read_to_string(&sheet).unwrap();
            let saved = change(&before);
            assert_ne!(saved, before, "{why}");
            fs::write(&sheet, &saved).unwrap();
            let unchanged = record.save_campaign_copy(root.path());
            assert_eq!(unchanged.as_ref(), Ok(&sheet), "{why} asks no question");
            assert_eq!(fs::read(&sheet).unwrap(), saved.as_bytes(), "{why}");
            record.initial.hp -= 1;
            record.save_campaign_copy(root.path()).unwrap();
            let refreshed = fs::read_to_string(&sheet).unwrap();
            assert!(refreshed.ends_with(&format!(" -->\n{mine}")), "{why}");
            assert!(!refreshed.contains('\r'), "{why}");
            assert!(!sheet.with_extension("md.splat-archive").exists(), "{why}");
        }
    }
    #[test]
    fn replace_keeps_the_personal_notes_of_an_edited_sheet() {
        let line = |text: &str| {
            let (_, tail) = text.split_once(MARKER).unwrap();
            format!("{MARKER}{}", tail.split_once('\n').unwrap().0)
        };
        let edits: [Change; 6] = [
            ("an edit with CRLF", &|text| {
                crlf(&text.replacen("Level 1", "Level 2", 1))
            }),
            ("another checksum", &|text| {
                text.replace(&line(text), &format!("{MARKER}0 -->"))
            }),
            ("a comment without its end", &|text| {
                text.replace(&line(text), line(text).trim_end_matches(" -->"))
            }),
            ("a comment without its start", &|text| {
                text.replace(&line(text), &line(text).replace("<!--", "<!-"))
            }),
            ("no checksum line", &|text| text.replace(&line(text), "")),
            ("nothing above the heading", &|text| {
                text[text.find("## Personal notes").unwrap()..].to_owned()
            }),
        ];
        let pasted = pasted();
        let notes = [("", ""), (" and a pasted checksum line", &*pasted)];
        let mut lost = Vec::new();
        for ((why, change), (more, pasted)) in
            edits.iter().flat_map(|edit| notes.map(|it| (edit, it)))
        {
            let why = format!("{why}{more}");
            let root = tempfile::tempdir().unwrap();
            let (record, sheet, mine) = sheet_with_notes(root.path(), pasted);
            let edited = change(&fs::read_to_string(&sheet).unwrap());
            fs::write(&sheet, &edited).unwrap();
            let error = record.save_campaign_copy(root.path()).unwrap_err();
            assert!(error.to_string().contains("local edits"), "{why}: {error}");
            let kept = record.overwrite_campaign_copy(root.path()).unwrap();
            assert_eq!(fs::read(&kept[0]).unwrap(), edited.as_bytes(), "{why}");
            let replaced = fs::read_to_string(&sheet).unwrap();
            let first = edited.starts_with("## ");
            let mine = if first { mine.trim_start() } else { &mine };
            if !replaced.ends_with(&format!(" -->\n{mine}")) {
                lost.push(why);
            }
        }
        assert!(lost.is_empty(), "Replace loses Personal notes: {lost:?}");
    }
    fn edit(path: &Path, words: &str) {
        let text = fs::read_to_string(path).unwrap();
        let edited = text.replacen("\n# ", &format!("\n{words}\n\n# "), 1);
        assert_ne!(edited, text);
        fs::write(path, edited).unwrap();
    }
    #[test]
    fn the_question_names_every_edited_file() {
        let root = tempfile::tempdir().unwrap();
        let record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let item = dependency_path(&record, root.path());
        edit(&item, "The wand hums.");
        edit(&creature, "She owes the smith.");
        let words = record.save_campaign_copy(root.path()).unwrap_err();
        let words = words.to_string();
        for path in [item, creature] {
            let path = path.display().to_string();
            assert!(words.contains(&path), "the question names {path}: {words}");
        }
    }
    #[test]
    fn replace_takes_only_the_files_and_versions_that_the_dm_saw() {
        use super::super::campaign_package::tests::tree;
        let root = tempfile::tempdir().unwrap();
        let mut record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let item = dependency_path(&record, root.path());
        record.initial.hp -= 1;
        let places = Destinations::default();
        let unedited = fs::read(&item).unwrap();
        edit(&item, "The wand hums.");
        edit(&creature, "She owes the smith.");
        let shown = asked(record.save_campaign_copy(root.path()));
        // A later edit, or an edited file that the question left out, stops the whole Replace.
        edit(&creature, "And the baker.");
        let before = tree(root.path());
        let replace =
            |shown: &[Edited]| record.overwrite_campaign_copy_to(root.path(), &places, shown);
        let now = asked(replace(&shown));
        assert_eq!(paths(&now), [&item, &creature]);
        assert_eq!(asked(replace(&now[..1])), now);
        assert_eq!(asked(replace(&now[1..])), now);
        assert_eq!(tree(root.path()), before);
        // So does an edited file that changes back or goes away.
        let edited = fs::read(&item).unwrap();
        for (why, text) in [("changed back", Some(&unedited)), ("went away", None)] {
            fs::remove_file(&item).unwrap();
            if let Some(text) = text {
                fs::write(&item, text).unwrap();
            }
            let before = tree(root.path());
            let again = replace(&now);
            assert_eq!(tree(root.path()), before, "the item {why}");
            assert_eq!(asked(again), now[1..], "the item {why}");
            fs::write(&item, &edited).unwrap();
        }
        // One file of the plan that Splat cannot read or write leaves the others as they were.
        let words = fs::read(&creature).unwrap();
        fs::write(&creature, b"\xff").unwrap();
        let before = tree(root.path());
        let error = replace(&now).unwrap_err().to_string();
        assert!(error.contains(&*creature.to_string_lossy()), "{error}");
        assert_eq!(tree(root.path()), before);
        fs::write(&creature, &words).unwrap();
        let before = tree(root.path());
        let read_only = |on| {
            let mut access = fs::metadata(&creature).unwrap().permissions();
            access.set_readonly(on);
            fs::set_permissions(&creature, access).unwrap();
        };
        read_only(true);
        let error = replace(&now).unwrap_err().to_string();
        assert!(error.contains("Example.md"), "{error}");
        assert_eq!(tree(root.path()), before, "the first file goes back");
        read_only(false);
        // Without the history, the DM's edits do not go.
        let config = tempfile::tempdir().unwrap();
        let history = config.path().join("history.sqlite");
        fs::create_dir(&history).unwrap();
        let open = splat_campaign::history::History::open(config.path(), root.path(), || 0);
        let error = replace(&now).unwrap_err().to_string();
        assert!(error.contains("history.sqlite"), "{error}");
        assert_eq!(tree(root.path()), before, "no copy and no change");
        fs::remove_dir(&history).unwrap();
        // Other line endings are the same version.
        let item_words = fs::read_to_string(&item).unwrap().replace('\n', "\r\n");
        fs::write(&item, &item_words).unwrap();
        let kept = replace(&now).unwrap();
        let bytes: Vec<_> = kept.iter().map(|path| fs::read(path).unwrap()).collect();
        assert_eq!(bytes, [item_words.into_bytes(), words]);
        for (path, words) in [(&item, "hums"), (&creature, "owes")] {
            assert!(!fs::read_to_string(path).unwrap().contains(words));
            assert_eq!(open.list(Some((path, &|_| false)), None).unwrap().len(), 1);
        }
        // With no edited file left, there is nothing to ask about.
        record.initial.hp = 9;
        let late = record.overwrite_campaign_copy_to(root.path(), &places, &now);
        assert_eq!(late, Ok(vec![]));
        assert!(fs::read_to_string(&creature).unwrap().contains(" HP: 9;"));
    }
    fn unreadable_copy(id: uuid::Uuid, intact: bool, notes: &str) -> String {
        let generated = format!(
            "---\nsplat_schema: 1\nsplat_id: {id}\nsplat_kind: creature\nsplat_name: Copy\n---\n\nSheet.\n"
        );
        let hash = if intact {
            checksum(&generated)
        } else {
            "0".repeat(64)
        };
        format!("{generated}{MARKER}{hash} -->\n{PERSONAL_NOTES}{notes}")
    }
    #[test]
    fn an_unreadable_copy_is_written_again_only_while_its_generated_words_are_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let mut record = super::super::tests::sample();
        let id = record.definition.splat_id;
        let creature = record.save_campaign_copy(root.path()).unwrap();
        fs::write(&creature, unreadable_copy(id, true, "Kept note.\n")).unwrap();
        record.definition.splat_name = "Refreshed".into();
        assert_eq!(record.save_campaign_copy(root.path()).unwrap(), creature);
        let refreshed = fs::read_to_string(&creature).unwrap();
        assert_eq!(
            Entry::parse("sheet.md", &refreshed).unwrap().name,
            "Refreshed"
        );
        assert!(refreshed.ends_with("Kept note.\n"));
        assert!(!creature.with_extension("md.splat-archive").exists());
        let rule = dependency_path(&record, root.path());
        let before = fs::read_to_string(&rule).unwrap();
        let rule_id = file_id(&before).named().unwrap();
        let old = unreadable_copy(rule_id, true, "Keep my annotation.\n");
        fs::write(&rule, &old).unwrap();
        let mut changed = record.clone();
        for item in &mut changed.inventory {
            item.definition["weight"] = serde_json::json!(2.0);
        }
        let other_path = dependency_path(&changed, root.path());
        assert_ne!(other_path, rule);
        let error = changed.save_campaign_copy(root.path()).unwrap_err();
        assert!(error.to_string().contains(&rule.display().to_string()));
        assert_eq!(fs::read_to_string(&rule).unwrap(), old);
        assert_eq!(fs::read_to_string(&creature).unwrap(), refreshed);
        assert!(!other_path.exists());
        let foreign = unreadable_copy(uuid::Uuid::new_v4(), true, "");
        fs::write(&rule, &foreign).unwrap();
        assert_eq!(
            paths(&asked(record.save_campaign_copy(root.path()))),
            [&rule]
        );
        assert_eq!(fs::read_to_string(&rule).unwrap(), foreign);
        fs::remove_file(&rule).unwrap();
        let changed = unreadable_copy(id, false, "Kept note.\n");
        fs::write(&creature, &changed).unwrap();
        assert_eq!(
            paths(&asked(record.save_campaign_copy(root.path()))),
            [&creature]
        );
        assert_eq!(fs::read_to_string(&creature).unwrap(), changed);
        let archive = creature.with_extension("md.splat-archive");
        assert_eq!(
            record.overwrite_campaign_copy(root.path()).unwrap(),
            std::slice::from_ref(&archive)
        );
        assert_eq!(fs::read_to_string(&archive).unwrap(), changed);
        let replaced = fs::read_to_string(&creature).unwrap();
        assert!(Entry::parse("sheet.md", &replaced).is_ok() && replaced.ends_with("Kept note.\n"));
    }
    #[test]
    fn fmt_f1_character_names_do_not_replace_another_character() {
        let record = super::super::tests::sample();
        let readable = crate::content::formats::fixture("Other.md", "splat_id: 00000000-0000-0000-0000-000000000099\nsplat_kind: creature\nsplat_name: Example\nsplat_creature: {}\n", "\nA different character's note.\n").unwrap();
        let odd = readable.replacen("splat_id:", "---custom: kept\nsplat_id:", 1);
        assert!(Entry::parse("Other.md", &odd).is_ok());
        let unreadable = unreadable_copy(uuid::Uuid::new_v4(), true, "");
        for other in [readable, odd, unreadable] {
            let root = tempfile::tempdir().unwrap();
            let path = record.campaign_path(root.path());
            assert_eq!(path.file_name().unwrap(), "Example.md");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &other).unwrap();
            let saved = record.save_campaign_copy(root.path()).unwrap();
            assert_ne!(saved, path);
            assert_eq!(fs::read_to_string(path).unwrap(), other);
        }
        // The same character may also play in a second campaign.
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("Old");
        fs::create_dir(&old).unwrap();
        let own = uuid::Uuid::new_v4();
        super::super::tests::campaign_file(root.path(), own);
        super::super::tests::campaign_file(&old, uuid::Uuid::new_v4());
        let foreign = record.save_campaign_copy(&old).unwrap();
        let before = fs::read(&foreign).unwrap();
        let places = Destinations::new(own, vec![]);
        let saved = record.save_campaign_copy_to(root.path(), &places).unwrap();
        assert_eq!(
            saved,
            record.campaign_path(root.path()),
            "save in the open campaign"
        );
        assert_eq!(fs::read(&foreign).unwrap(), before);

        // Sync can take away the open campaign's sheet and manifest together.
        fs::remove_file(root.path().join("Campaign.md")).unwrap();
        fs::remove_file(&saved).unwrap();
        let mut newer = record;
        newer.initial.hp += 1;
        let next = newer.save_campaign_copy_to(root.path(), &places).unwrap();
        assert_eq!(
            next, saved,
            "a missing manifest does not give Old the sheet"
        );
        assert_eq!(fs::read(foreign).unwrap(), before);
    }
    #[test]
    fn overwrite_that_fails_its_checks_changes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let mut record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let dependency = dependency_path(&record, root.path());
        fs::remove_file(&dependency).unwrap();
        fs::write(&creature, "My edited creature").unwrap();
        record.definition.splat_name = "New name".into();
        let shown = asked(record.save_campaign_copy(root.path()));
        assert_eq!(paths(&shown), [&creature]);
        let manifest = root
            .path()
            .join(campaign_package::FOLDER)
            .join("Package.md");
        let current = fs::read_to_string(&manifest).unwrap();
        let unsupported = current.replacen("splat_import_form: 3", "splat_import_form: 2", 1);
        assert_ne!(current, unsupported);
        fs::write(&manifest, &unsupported).unwrap();
        let error = record
            .overwrite_campaign_copy_to(root.path(), &Destinations::default(), &shown)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Package.md") && error.contains("splat_import_form"));
        assert_eq!(fs::read_to_string(&manifest).unwrap(), unsupported);
        assert_eq!(fs::read_to_string(&creature).unwrap(), "My edited creature");
        assert!(!creature.with_extension("md.splat-archive").exists());
        assert!(!dependency.exists());
    }
}
