//! Generated campaign content. Preflight every note before replacing any of the bundle.
use super::EntitySnapshot;
use super::campaign_package::{self, Destinations};
use super::disk;
pub(super) use crate::content::generated::{PERSONAL_NOTES, parts, stamped};
use crate::content::{Entry, file_id};
use std::collections::BTreeSet;
use std::{
    fmt, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
/// A file that changes during a save sends the save back to read it again. Another Splat writer
/// is the usual cause, and it finishes in moments.
const ATTEMPTS: usize = 8;

/// Why a campaign copy was not saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CampaignCopyError {
    /// A note fails its checksum, so it has local edits. `overwrite_campaign_copy` can replace
    /// them. A file that only changed during the save is not a conflict.
    Conflict(PathBuf),
    Failed(String),
}
impl fmt::Display for CampaignCopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict(path) => write!(
                f,
                "Campaign character copy has local edits; kept unchanged: {}. Move it aside to resume generated updates.",
                path.display()
            ),
            Self::Failed(message) => f.write_str(message),
        }
    }
}
impl std::error::Error for CampaignCopyError {}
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

/// What a save does with a note that has local edits.
#[derive(Clone, Copy, PartialEq)]
enum OnEdits {
    Stop,
    Archive,
}
/// A note to publish. `edited` means its current bytes go to an archive first.
pub(super) struct Note {
    pub(super) path: PathBuf,
    previous: Option<String>,
    text: String,
    edited: bool,
}

impl Note {
    /// The destination of a reviewed move. Preflight has already refused local edits.
    pub(super) fn publish(&self, saving: &campaign_package::Saving) -> Result<(), String> {
        campaign_package::replace(saving, &self.path, self.previous.as_deref(), &self.text)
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
    pub fn save_campaign_copy(&self, campaign: &Path) -> Result<PathBuf, CampaignCopyError> {
        self.save_campaign_copy_to(campaign, &Destinations::default())
    }
    /// Saves this copy, with its definitions routed to these destinations.
    pub fn save_campaign_copy_to(
        &self,
        campaign: &Path,
        destinations: &Destinations,
    ) -> Result<PathBuf, CampaignCopyError> {
        self.publish(campaign, destinations, OnEdits::Stop)?;
        self.current_campaign_path(campaign, &[])
    }

    /// A fixture needs the files but never uses the return path. Keep every save
    /// check and write. Only the walk to locate the published copy is unnecessary.
    #[cfg(feature = "test-support")]
    pub fn seed_campaign_copy(
        &self,
        campaign: &Path,
        destinations: &Destinations,
    ) -> Result<(), CampaignCopyError> {
        self.publish(campaign, destinations, OnEdits::Stop)
            .map(drop)
    }

    fn current_campaign_path(
        &self,
        campaign: &Path,
        planned: &[(PathBuf, String)],
    ) -> Result<PathBuf, CampaignCopyError> {
        let (entries, errors) = crate::content::read_directory(campaign)?;
        let mut paths: Vec<_> = entries
            .iter()
            .filter(|entry| entry.id == self.definition.splat_id)
            .map(|entry| campaign.join(&entry.path))
            .collect();
        // A new definition can have a different ID. Never silently detach an unreadable
        // dependency from its sheet. A replacement at the same path has its own checks.
        let mut required = BTreeSet::new();
        if !errors.is_empty()
            && !planned.is_empty()
            && let Some(sheet) = entries
                .iter()
                .find(|entry| entry.id == self.definition.splat_id)
        {
            for reference in crate::content::required_references(sheet).or_stop()? {
                if let crate::content::Reference::Id(id) = reference {
                    required.insert(id);
                }
            }
        }
        let replacing: BTreeSet<_> = planned.iter().map(|(path, _)| path).collect();
        for error in errors {
            let path = campaign.join(&error.path);
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            // A copy whose properties name this sheet is its file, whatever Splat can read of
            // it. The checksum then decides, as for any copy: a refresh writes unchanged
            // generated words again, and Replace archives changed ones first. Words below the
            // properties never make a file this sheet's, and a broken neighbour property does
            // not hide its id (`file_id`).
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
                // The last path also protects a renamed sheet whose identity was
                // removed by an outside edit. Never infer that the file is gone.
                let remembered = self.path_record(campaign);
                if let Ok(relative) = fs::read_to_string(&remembered) {
                    let relative = Path::new(relative.trim());
                    if relative
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                    {
                        let path = campaign.join(relative);
                        if path.exists() {
                            return Ok(path);
                        }
                    } else {
                        return Err("Character path record needs repair.".into());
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
    fn path_record(&self, campaign: &Path) -> PathBuf {
        self.path_record_file(campaign).path()
    }

    /// The sheet's hidden path record: a file Splat owns (`Owned::PathRecord`).
    fn path_record_file<'a>(
        &self,
        campaign: &'a Path,
    ) -> splat_campaign::file_batch::owned::Owned<'a> {
        splat_campaign::file_batch::owned::Owned::PathRecord {
            campaign,
            sheet: self.definition.splat_id,
        }
    }
    /// Saves this copy over local edits, with the same checks and order as any save. The bytes
    /// it replaces go to an archive, and readable personal notes carry over. Returns the
    /// archives that hold edits.
    pub fn overwrite_campaign_copy(
        &self,
        campaign: &Path,
    ) -> Result<Vec<PathBuf>, CampaignCopyError> {
        self.overwrite_campaign_copy_to(campaign, &Destinations::default())
    }
    pub fn overwrite_campaign_copy_to(
        &self,
        campaign: &Path,
        destinations: &Destinations,
    ) -> Result<Vec<PathBuf>, CampaignCopyError> {
        self.publish(campaign, destinations, OnEdits::Archive)
    }
    fn publish(
        &self,
        campaign: &Path,
        destinations: &Destinations,
        on_edits: OnEdits,
    ) -> Result<Vec<PathBuf>, CampaignCopyError> {
        self.publish_in(campaign, destinations, on_edits, Scope::Refresh)
    }
    /// Apply writes only the package notes that its moves target.
    pub(super) fn save_for_apply(
        &self,
        campaign: &Path,
        destinations: &Destinations,
        shared: &BTreeSet<PathBuf>,
    ) -> Result<(), CampaignCopyError> {
        self.publish_in(
            campaign,
            destinations,
            OnEdits::Stop,
            Scope::Apply { shared },
        )
        .map(drop)
    }
    /// Preflight a sheet and return the local definitions it would write.
    pub(super) fn destinations(
        &self,
        campaign: &Path,
        destinations: &Destinations,
        manifest: &campaign_package::Manifest,
    ) -> Result<Vec<Note>, CampaignCopyError> {
        self.validate()?;
        if !campaign.is_absolute() || !campaign.is_dir() {
            return Err("Campaign folder is unavailable; character copy was not saved.".into());
        }
        let mut plan = self.plan(campaign, destinations, OnEdits::Stop, manifest.clone())?;
        plan.staged.pop(); // The sheet itself comes last.
        Ok(plan.staged)
    }
    fn publish_in(
        &self,
        campaign: &Path,
        destinations: &Destinations,
        on_edits: OnEdits,
        scope: Scope<'_>,
    ) -> Result<Vec<PathBuf>, CampaignCopyError> {
        self.validate()?;
        if !campaign.is_absolute() || !campaign.is_dir() {
            return Err("Campaign folder is unavailable; character copy was not saved.".into());
        }
        let mut archived = Vec::new();
        for _ in 0..ATTEMPTS {
            #[cfg(feature = "test-support")]
            let saving = campaign_package::saving_to(campaign, destinations);
            #[cfg(not(feature = "test-support"))]
            let saving = campaign_package::saving();
            let manifest = campaign_package::Manifest::read(&saving, campaign)?;
            let plan = self.plan(campaign, destinations, on_edits, manifest)?;
            if self.write(&saving, campaign, plan, scope, &mut archived)? {
                return Ok(archived);
            }
        }
        Err("A campaign character copy kept changing during the save. The next refresh tries again.".into())
    }
    /// Plan a save against the manifest on disk or the one Apply is about to commit.
    fn plan(
        &self,
        campaign: &Path,
        destinations: &Destinations,
        on_edits: OnEdits,
        manifest: campaign_package::Manifest,
    ) -> Result<Plan, CampaignCopyError> {
        let mut staged = Vec::new();
        let path = self.path_record(campaign);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.is_file() => {
                return Err(format!(
                    "{} must be a file. Move it aside and try again.",
                    path.display()
                )
                .into());
            }
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(splat_content::file_fault::on_read(&path)(e).into());
            }
            _ => {}
        }
        let routed =
            campaign_package::route(manifest, campaign, destinations, self.content_notes()?)?;
        let character_path = self.current_campaign_path(campaign, &routed.notes)?;
        for (path, markdown) in &routed.notes {
            let mut path = path.clone();
            if path == self.campaign_path(campaign) {
                path = character_path.clone();
            }
            let previous = match fs::read_to_string(&path) {
                Ok(text) => Some(text),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(_) => {
                    return Err(format!("Could not read campaign copy: {}", path.display()).into());
                }
            };
            let copy = previous.as_deref().map(parts);
            let occupant = previous.as_deref().and_then(|text| file_id(text).named());
            if path == character_path && occupant.is_some_and(|id| id != self.definition.splat_id) {
                return Err(
                    "A different character already uses this file name. No file was replaced."
                        .into(),
                );
            }
            // A file that Splat cannot read is this note's generated copy only when its
            // properties name this note. Any other one is the DM's, whatever its checksum. So
            // is a note of another id at this path, also when it parses: it is not overwritten.
            let foreign = occupant != file_id(markdown).named()
                && previous.as_deref().is_some_and(|text| {
                    occupant.is_some() || Entry::parse("note.md", text).is_err()
                });
            let edited = foreign || copy.as_ref().is_some_and(|copy| !copy.intact);
            if edited && on_edits == OnEdits::Stop {
                return Err(conflict(&path));
            }
            let notes = copy.map_or(PERSONAL_NOTES, |copy| copy.notes);
            let text = stamped(markdown, notes);
            let relative = path.strip_prefix(campaign).unwrap_or(&path);
            Entry::parse_generated(&relative.to_string_lossy(), &text)?;
            staged.push(Note {
                path,
                previous,
                text,
                edited,
            });
        }
        Ok(Plan {
            routed,
            staged,
            character_path,
        })
    }
    /// The guarded writes of a plan. False means that a file changed since it was read, so
    /// nothing the plan read still holds.
    fn write(
        &self,
        saving: &campaign_package::Saving,
        campaign: &Path,
        plan: Plan,
        scope: Scope<'_>,
        archived: &mut Vec<PathBuf>,
    ) -> Result<bool, CampaignCopyError> {
        let Plan {
            routed,
            staged,
            character_path,
        } = plan;
        // A file that moved since it was read sends the save back to read it again.
        for write in &routed.shared {
            if let Scope::Apply { shared } = scope
                && !shared.contains(&write.path)
            {
                continue;
            }
            if !answer(
                &write.path,
                write.publish(saving)?,
                "Could not update a package note.",
            )? {
                return Ok(false);
            }
        }
        if let Some((previous, text)) = &routed.manifest {
            let path = campaign.join(campaign_package::FOLDER).join("Package.md");
            let words = "Could not save the campaign package.";
            if !put(&path, previous.as_deref(), text, words)? {
                return Ok(false);
            }
        }
        // Dependencies precede the creature. A filesystem failure may leave updated dependencies,
        // but never a new creature whose dependency files have not yet been published.
        for note in staged {
            // Rewriting the same words costs an fsync per note, and changes the file's time.
            // A later read of the same sheet differs only in when it was read.
            if note
                .previous
                .as_deref()
                .is_some_and(|previous| same_but_read_time(previous, &note.text))
            {
                if fs::read_to_string(&note.path).ok() != note.previous {
                    return Ok(false);
                }
                continue;
            }
            let mut words = "Could not save campaign copy.";
            if let Some(previous) = &note.previous {
                // An early look, so no archive is made for a file that already changed. The
                // write checks again, at the swap.
                if fs::read_to_string(&note.path).ok().as_ref() != Some(previous) {
                    return Ok(false);
                }
                if note.edited {
                    report(archived, archive_copy(&note.path, previous)?.into_path());
                }
                words = "Could not replace campaign copy.";
            }
            if !put(&note.path, note.previous.as_deref(), &note.text, words)? {
                return Ok(false);
            }
        }
        let relative = character_path
            .strip_prefix(campaign)
            .map_err(|e| e.to_string())?
            .to_string_lossy();
        disk::owned(self.path_record_file(campaign), relative.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(true)
    }
}

/// Which save this is (`save_for_apply`).
#[derive(Clone, Copy)]
enum Scope<'a> {
    /// An ordinary save: a refresh, Party, Replace.
    Refresh,
    /// A save that Apply starts. `shared` holds the package notes of its moves.
    Apply { shared: &'a BTreeSet<PathBuf> },
}

/// What a save read and decided, before it writes anything.
struct Plan {
    routed: campaign_package::Routed,
    staged: Vec<Note>,
    character_path: PathBuf,
}

fn conflict(path: &Path) -> CampaignCopyError {
    CampaignCopyError::Conflict(path.to_path_buf())
}
/// Whether two copies hold the same sheet and notes, whenever each was read.
fn same_but_read_time(previous: &str, next: &str) -> bool {
    let facts = |text: &'_ str| {
        let copy = parts(text);
        let lines: Vec<String> = copy
            .generated
            .lines()
            .filter(|line| {
                let line = line.trim_start().trim_start_matches('>').trim_start();
                !line.starts_with("fetched_at:") && !line.starts_with("raw_fetched_at:")
            })
            .map(str::to_owned)
            .collect();
        (copy.intact, lines, copy.notes.to_owned())
    };
    previous == next || facts(previous) == facts(next)
}
/// Puts `after` at `path` only while the file holds `expected`, through the one conditional
/// write (`disk::write`). `Ok(false)`: the file changed since it was read, and the save reads it
/// again; `words` say what failed otherwise.
fn put(
    path: &Path,
    expected: Option<&str>,
    after: &str,
    words: &'static str,
) -> Result<bool, CampaignCopyError> {
    answer(
        path,
        disk::write(path, expected.map(str::as_bytes), after.as_bytes()),
        words,
    )
}
fn answer(
    path: &Path,
    written: splat_campaign::file_batch::Written,
    words: &'static str,
) -> Result<bool, CampaignCopyError> {
    use splat_campaign::file_batch::{Refusal, Written};
    match written {
        Written::Done(()) => Ok(true),
        Written::Refused(Refusal::Changed | Refusal::Exists | Refusal::Unreadable(_)) => Ok(false),
        Written::Refused(Refusal::Io(_)) => Err(words.into()),
        // An outside file is kept beside: its words name both files, and the save stops.
        outcome @ Written::NotRestored { .. } => {
            Err(outcome.words(path).unwrap_or_default().into())
        }
    }
}
/// An archive that holds a campaign copy's exact bytes (`archive_copy`): what keeps its words
/// when Splat removes the copy (`disk::remove`). Only `archive_copy` makes one.
pub(super) struct Archive(PathBuf);

impl Archive {
    pub(super) fn into_path(self) -> PathBuf {
        self.0
    }

    /// The archive still holds `bytes`: an archive may be deleted at any time.
    pub(super) fn holds(&self, bytes: &[u8]) -> bool {
        fs::read(&self.0).is_ok_and(|held| held == bytes)
    }
}

/// Keeps `text` in the first archive name that holds it or is unused, and never overwrites an
/// archive. These names do not end in `.md`, so the content reader skips them.
pub(super) fn archive_copy(path: &Path, text: &str) -> Result<Archive, CampaignCopyError> {
    let base = path.with_extension("md.splat-archive");
    let parent = path.parent().ok_or("Invalid campaign copy path")?;
    fs::create_dir_all(parent).map_err(|_| "Could not create campaign character folder.")?;
    for archive in std::iter::once(base.clone())
        .chain((1u32..).map(|n| PathBuf::from(format!("{}.{n}", base.display()))))
    {
        match fs::read(&archive) {
            Ok(bytes) if bytes == text.as_bytes() => return Ok(Archive(archive)),
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(splat_content::file_fault::on_read(&archive)(e).into()),
        }
        match disk::create(&archive, text.as_bytes()) {
            Ok(()) => return Ok(Archive(archive)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(splat_content::file_fault::on_write(&archive)(e).into()),
        }
    }
    Err("Could not choose an archive name.".into())
}
fn report(archived: &mut Vec<PathBuf>, archive: PathBuf) {
    if !archived.contains(&archive) {
        archived.push(archive);
    }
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
        )
        .unwrap()
        .notes
    }
    fn dependency_path(record: &EntitySnapshot, campaign: &Path) -> PathBuf {
        routed_notes(record, campaign).remove(0).0
    }
    #[cfg(unix)]
    #[test]
    fn unchanged_copy_keeps_its_file() {
        use std::os::unix::fs::MetadataExt;
        let root = tempfile::tempdir().unwrap();
        let record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let inode = fs::metadata(&creature).unwrap().ino();
        record.save_campaign_copy(root.path()).unwrap();
        assert_eq!(fs::metadata(&creature).unwrap().ino(), inode);
    }
    #[test]
    fn a_later_read_of_the_same_sheet_keeps_its_file_and_a_change_replaces_it() {
        use std::os::unix::fs::MetadataExt;
        let root = tempfile::tempdir().unwrap();
        let mut record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let inode = fs::metadata(&creature).unwrap().ino();
        record.source.fetched_at += 100;
        record.source.raw_fetched_at += 100;
        record.save_campaign_copy(root.path()).unwrap();
        assert_eq!(fs::metadata(&creature).unwrap().ino(), inode);
        record.initial.hp -= 1;
        record.save_campaign_copy(root.path()).unwrap();
        assert_ne!(fs::metadata(&creature).unwrap().ino(), inode);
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
            record.save_campaign_copy(root.path()),
            Err(CampaignCopyError::Conflict(creature.clone()))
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
        // The next ordinary refresh has nothing left to object to.
        record.save_campaign_copy(root.path()).unwrap();
    }

    /// A generated copy in a layout that Splat does not read.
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
        // An intact checksum allows a refresh even if the generated text cannot be parsed.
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
        // A copy of another note where this character's rule goes is the DM's file too.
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
            record.save_campaign_copy(root.path()),
            Err(CampaignCopyError::Conflict(rule.clone()))
        );
        assert_eq!(fs::read_to_string(&rule).unwrap(), foreign);

        // A copy whose properties name another character is the DM's file, whatever its notes
        // say: only its properties name a file's id (`file_id`). A refresh stops on the
        // dependency above and changes nothing.
        let another = unreadable_copy(uuid::Uuid::new_v4(), true, &format!("splat_id: {id}\n"));
        let kept = another;
        fs::write(&creature, &kept).unwrap();
        assert_eq!(
            record.save_campaign_copy(root.path()),
            Err(CampaignCopyError::Conflict(rule.clone()))
        );
        assert_eq!(fs::read_to_string(&creature).unwrap(), kept);
        assert!(!creature.with_extension("md.splat-archive").exists());

        // With a change in it, this sheet's copy stops a refresh, and Replace archives it.
        fs::remove_file(&rule).unwrap();
        let changed = unreadable_copy(id, false, "Kept note.\n");
        fs::write(&creature, &changed).unwrap();
        assert_eq!(
            record.save_campaign_copy(root.path()),
            Err(CampaignCopyError::Conflict(creature.clone()))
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

        // The DM moves the copy, and a tool writes its id without hyphens in upper case, or
        // leaves a neighbour property unfinished. The copy is still this sheet's file: a
        // refresh writes it there, and the old path stays empty.
        let moved = root.path().join("Characters/Moved.md");
        fs::remove_file(&creature).unwrap();
        let simple = id.simple().to_string().to_uppercase();
        for properties in [
            format!(
                "splat_schema: 1\nsplat_id: {simple}\nsplat_kind: creature\nsplat_name: Copy\n"
            ),
            format!("splat_schema: 2\nsplat_id: {id}\nsplat_kind: creature\nsplat_name: [\n"),
        ] {
            let generated = format!("---\n{properties}---\n\nSheet.\n");
            let text = format!(
                "{generated}{MARKER}{} -->\n{PERSONAL_NOTES}",
                checksum(&generated)
            );
            let _ = fs::remove_file(record.path_record(root.path()));
            fs::write(&moved, &text).unwrap();
            assert_eq!(
                record.save_campaign_copy(root.path()).unwrap(),
                moved,
                "{properties}"
            );
            assert!(
                !creature.exists(),
                "a second copy of the sheet: {properties}"
            );
        }
    }

    #[test]
    fn fmt_f1_character_names_do_not_replace_another_character() {
        let record = super::super::tests::sample();
        let readable = crate::content::formats::fixture("Other.md", "splat_id: 00000000-0000-0000-0000-000000000099\nsplat_kind: creature\nsplat_name: Example\nsplat_creature: {}\n", "\nA different character's note.\n").unwrap();
        // The properties name the other character: also in a copy that Splat cannot read, and
        // with a property that looks like their end.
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
    }
    #[test]
    fn overwrite_carries_readable_personal_notes_over() {
        let root = tempfile::tempdir().unwrap();
        let record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let original = fs::read_to_string(&creature).unwrap();
        let edited = format!("---\nEdited: yes\n{}My own notes.\n", &original[4..]);
        fs::write(&creature, &edited).unwrap();

        record.overwrite_campaign_copy(root.path()).unwrap();

        let replaced = fs::read_to_string(&creature).unwrap();
        assert_eq!(replaced, original.clone() + "My own notes.\n");
        assert_eq!(
            fs::read_to_string(creature.with_extension("md.splat-archive")).unwrap(),
            edited
        );
    }
    #[test]
    fn overwrite_clears_every_conflict_in_the_bundle_and_reports_each_archive() {
        let root = tempfile::tempdir().unwrap();
        let record = super::super::tests::sample();
        record.save_campaign_copy(root.path()).unwrap();
        let notes = routed_notes(&record, root.path());
        for (path, _) in &notes {
            fs::write(path, "Edited note").unwrap();
        }
        let archived = record.overwrite_campaign_copy(root.path()).unwrap();
        assert_eq!(archived.len(), notes.len());
        for (path, markdown) in &notes {
            assert!(fs::read_to_string(path).unwrap().starts_with(markdown));
        }
        record.save_campaign_copy(root.path()).unwrap();
        // R18: an intact note of another id at a dependency's path is not overwritten by a
        // save; Replace archives its bytes before it writes.
        let (path, _) = &notes[0];
        let other = stamped(
            &crate::content::formats::fixture(
                "Other.md",
                &format!(
                    "splat_id: {}\nsplat_kind: rule\nsplat_name: Other rule\nsplat_rule: {{}}\n",
                    uuid::Uuid::from_u128(77)
                ),
                "\nAnother rule.\n",
            )
            .unwrap(),
            PERSONAL_NOTES,
        );
        assert!(parts(&other).intact);
        fs::write(path, &other).unwrap();
        assert_eq!(
            record.save_campaign_copy(root.path()),
            Err(CampaignCopyError::Conflict(path.clone()))
        );
        assert_eq!(fs::read_to_string(path).unwrap(), other);
        let archived = record.overwrite_campaign_copy(root.path()).unwrap();
        let archive = archived
            .iter()
            .find(|archive| archive.starts_with(path.parent().unwrap()))
            .unwrap();
        assert_eq!(fs::read_to_string(archive).unwrap(), other);
        assert!(fs::read_to_string(path).unwrap().starts_with(&notes[0].1));
    }
    #[test]
    fn overwrite_that_fails_its_checks_changes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let mut record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        let dependency = dependency_path(&record, root.path());
        fs::remove_file(&dependency).unwrap();
        fs::write(&creature, "My edited creature").unwrap();
        let manifest = root
            .path()
            .join(campaign_package::FOLDER)
            .join("Package.md");
        let current = fs::read_to_string(&manifest).unwrap();
        let unsupported = current.replacen("splat_import_form: 3", "splat_import_form: 2", 1);
        assert_ne!(current, unsupported);
        fs::write(&manifest, &unsupported).unwrap();
        record.definition.splat_name = "New name".into();

        let error = record
            .overwrite_campaign_copy(root.path())
            .unwrap_err()
            .to_string();
        assert!(error.contains("Package.md") && error.contains("splat_import_form"));
        assert_eq!(fs::read_to_string(&manifest).unwrap(), unsupported);
        assert_eq!(fs::read_to_string(&creature).unwrap(), "My edited creature");
        assert!(!creature.with_extension("md.splat-archive").exists());
        assert!(!dependency.exists());
    }
    #[test]
    fn overwrite_gets_past_an_edited_note_that_no_longer_parses() {
        let root = tempfile::tempdir().unwrap();
        let record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        // Frontmatter that the reader tries to parse, and cannot.
        fs::write(&creature, "---\nsplat_schema: 2\nsplat_id: nope\n---\n").unwrap();
        record.overwrite_campaign_copy(root.path()).unwrap();
        record.save_campaign_copy(root.path()).unwrap();
    }
    #[test]
    fn a_second_overwrite_of_the_same_edits_adds_no_archive() {
        let root = tempfile::tempdir().unwrap();
        let record = super::super::tests::sample();
        let creature = record.save_campaign_copy(root.path()).unwrap();
        fs::write(&creature, "Edited").unwrap();
        record.overwrite_campaign_copy(root.path()).unwrap();
        fs::write(&creature, "Edited").unwrap();
        let archived = record.overwrite_campaign_copy(root.path()).unwrap();
        assert_eq!(archived, [creature.with_extension("md.splat-archive")]);
        let next = creature.with_extension("md.splat-archive.1");
        assert!(!next.exists());
        fs::write(&creature, "Different edits").unwrap();
        let another = record.overwrite_campaign_copy(root.path()).unwrap();
        assert_eq!(another, [next]);
        assert_eq!(fs::read_to_string(&archived[0]).unwrap(), "Edited");
        assert_eq!(fs::read_to_string(&another[0]).unwrap(), "Different edits");
    }
    /// Sync and a refresh can save one character at the same time. Neither is a local edit.
    #[test]
    fn splats_own_concurrent_saves_are_not_conflicts_and_keep_personal_notes() {
        let root = tempfile::tempdir().unwrap();
        let mut one = super::super::tests::sample();
        let creature = one.save_campaign_copy(root.path()).unwrap();
        let annotated = fs::read_to_string(&creature).unwrap() + "My personal notes.\n";
        fs::write(&creature, annotated).unwrap();
        let mut two = one.clone();
        one.initial.temporary_hp = 1;
        two.initial.temporary_hp = 2;
        let start = |record: EntitySnapshot, force: bool, campaign: PathBuf| {
            std::thread::spawn(move || {
                (0..40)
                    .filter(|_| {
                        let saved = if force {
                            record.overwrite_campaign_copy(&campaign).map(|_| ())
                        } else {
                            record.save_campaign_copy(&campaign).map(|_| ())
                        };
                        matches!(saved, Err(CampaignCopyError::Conflict(_)))
                    })
                    .count()
            })
        };
        for force in [false, true] {
            let first = start(one.clone(), force, root.path().to_path_buf());
            let second = start(two.clone(), false, root.path().to_path_buf());
            assert_eq!(first.join().unwrap() + second.join().unwrap(), 0);
        }
        assert!(
            fs::read_to_string(&creature)
                .unwrap()
                .ends_with("My personal notes.\n")
        );
        assert!(!creature.with_extension("md.splat-archive").exists());
    }
}
