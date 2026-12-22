//! A preview owns the only list a clean-up can delete. A later scan cannot add to it.
use crate::{
    content::{file_id, walk_files},
    content_workspace::CampaignDocument,
    persistence::Campaign,
};
use splat_campaign::file_batch::{self, Identity, Print, Seen, trash::Bin};
use splat_content::file_fault::on_read;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

/// Only names produced by character::campaign::archive_copy, including its numbered
/// alternatives.
fn archive_name(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let (note, suffix) = name.rsplit_once(".md.splat-archive")?;
    let numbered = suffix.strip_prefix('.').is_some_and(|number| {
        !number.starts_with('0')
            && number.bytes().all(|b| b.is_ascii_digit())
            && number.parse::<u32>().is_ok()
    });
    (!note.is_empty() && (suffix.is_empty() || numbered)).then_some(name)
}

struct Archive {
    /// The folder relative to the preview's campaign root and one filename.
    folder: PathBuf,
    name: String,
    identity: Identity,
    print: Print,
    bin: Arc<Bin>,
}

#[derive(Default)]
pub(crate) struct Preview {
    files: Vec<Archive>,
    pub permanent: usize,
    root: PathBuf,
    pub faults: Vec<String>,
}

pub(crate) enum Line {
    Fault(String),
    Folder(String),
    File(String),
}

#[derive(Default)]
pub(crate) struct Report {
    pub deleted: usize,
    pub trashed: usize,
    pub faults: Vec<String>,
}

/// The campaign may itself have been opened through a link. Below its resolved root,
/// skip links and other campaigns, including a folder replaced since the preview.
fn in_campaign(root: &Path, path: &Path) -> Result<bool, String> {
    if path.canonicalize().map_err(on_read(path))? != path {
        return Ok(false);
    }
    for folder in path.ancestors().skip(1) {
        if folder == root {
            return Ok(true);
        }
        let manifest = folder.join("Campaign.md");
        if manifest.try_exists().map_err(on_read(&manifest))? {
            return Ok(false);
        }
    }
    Ok(false)
}

/// Check the registration against the folder on both sides of the question. For a
/// renamed manifest use the normal campaign reader, which also checks its identity.
fn campaign_root(campaign: &Campaign) -> Result<PathBuf, String> {
    let root = campaign
        .path
        .canonicalize()
        .map_err(on_read(&campaign.path))?;
    let manifest = root.join("Campaign.md");
    match fs::read_to_string(&manifest) {
        Ok(text) if file_id(&text).named() == Some(campaign.id) => {}
        Ok(_) => {
            return Err(
                "Campaign.md does not match this campaign. Check the folder in Settings.".into(),
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            CampaignDocument::load(campaign)?;
        }
        Err(e) => return Err(on_read(&manifest)(e)),
    }
    Ok(root)
}

pub(crate) const AGES: [u32; 4] = [7, 30, 90, 365];

fn older_than(age: Duration, days: u32) -> bool {
    age > Duration::from_secs(u64::from(days) * 86_400)
}

/// The Settings list needs only file dates. The preview repeats the same walk and
/// reads the selected copies, so an old count never authorizes a deletion.
fn visit(
    root: &Path,
    now: SystemTime,
    mut archive: impl FnMut(&Path, &str, Identity, Duration) -> Result<(), String>,
) -> Result<Vec<String>, String> {
    let mut faults = Vec::new();
    let mut inspect = |path: PathBuf| -> Result<(), String> {
        let Some(name) = archive_name(&path) else {
            return Ok(());
        };
        let Some(folder) = path.parent().and_then(|p| p.strip_prefix(root).ok()) else {
            return Ok(());
        };
        let identity = Identity::of(&path).map_err(on_read(&path))?;
        let meta = fs::symlink_metadata(&path).map_err(on_read(&path))?;
        if meta.is_file() && in_campaign(root, &path)? {
            let modified = meta.modified().map_err(on_read(&path))?;
            archive(
                folder,
                name,
                identity,
                now.duration_since(modified).unwrap_or_default(),
            )?;
        }
        Ok(())
    };
    walk_files(root, &mut |item| {
        if let Err(error) = item
            .map_err(|fault| {
                format!(
                    "Could not check {}. {}",
                    fault
                        .path
                        .strip_prefix(root)
                        .unwrap_or(fault.path)
                        .display(),
                    fault.message
                )
            })
            .and_then(&mut inspect)
        {
            faults.push(error);
        }
    })
    .map_err(on_read(root))?;
    Ok(faults)
}

#[derive(Default)]
pub(crate) struct Counts {
    pub matches: [usize; AGES.len()],
    pub incomplete: bool,
}

impl Counts {
    pub fn read(campaign: &Campaign, now: SystemTime) -> Result<Self, String> {
        let root = campaign_root(campaign)?;
        let mut counts = Self::default();
        let faults = visit(&root, now, |_, _, _, age| {
            for (n, days) in counts.matches.iter_mut().zip(AGES) {
                *n += usize::from(older_than(age, days));
            }
            Ok(())
        })?;
        counts.incomplete = !faults.is_empty();
        Ok(counts)
    }
}

impl Preview {
    pub fn read(campaign: &Campaign, days: u32, now: SystemTime) -> Result<Self, String> {
        let root = campaign_root(campaign)?;
        let mut preview = Self {
            root: root.clone(),
            ..Default::default()
        };
        let mut bins = HashMap::new();
        preview.faults = visit(&root, now, |folder, name, identity, age| {
            if !older_than(age, days) {
                return Ok(());
            }
            let path = root.join(folder).join(name);
            let bytes = fs::read(&path).map_err(on_read(&path))?;
            let bin = bins
                .entry(folder.to_owned())
                .or_insert_with(|| Arc::new(Bin::of(&root.join(folder))));
            preview.permanent += usize::from(!bin.is_trash());
            preview.files.push(Archive {
                folder: folder.to_owned(),
                name: name.to_owned(),
                identity,
                print: Print::of(&bytes),
                bin: bin.clone(),
            });
            Ok(())
        })?;
        Ok(preview)
    }

    pub fn count(&self) -> usize {
        self.files.len()
    }

    /// The faults, then each folder and its files, with the destination where it differs.
    pub fn lines(&self) -> Vec<Line> {
        let mut lines: Vec<_> = self.faults.iter().cloned().map(Line::Fault).collect();
        let mixed = self.permanent > 0 && self.permanent < self.count();
        for (at, file) in self.files.iter().enumerate() {
            if at == 0 || self.files[at - 1].folder != file.folder {
                lines.push(Line::Folder(if file.folder.as_os_str().is_empty() {
                    "Campaign folder".to_owned()
                } else {
                    file.folder.display().to_string()
                }));
            }
            let name = &file.name;
            lines.push(Line::File(match file.bin.is_trash() {
                _ if !mixed => name.clone(),
                true => format!("{name} (Trash)"),
                false => format!("{name} (permanent)"),
            }));
        }
        lines
    }

    pub fn delete(self, campaign: &Campaign) -> Report {
        let mut report = Report::default();
        let root = match campaign_root(campaign) {
            Ok(path) if path == self.root => path,
            Ok(_) => {
                report
                    .faults
                    .push("The campaign folder changed. Preview the archives again.".into());
                return report;
            }
            Err(error) => {
                report.faults.push(error);
                return report;
            }
        };
        for archive in self.files {
            let relative = archive.folder.join(&archive.name);
            let path = &root.join(&relative);
            let unchanged = in_campaign(&root, path).and_then(|inside| {
                Ok(inside && Identity::of(path).map_err(on_read(path))? == archive.identity)
            });
            match unchanged {
                Ok(true) => {}
                Ok(false) => {
                    report
                        .faults
                        .push(format!("{} changed. Splat skipped it.", relative.display()));
                    continue;
                }
                Err(error) => {
                    report.faults.push(error);
                    continue;
                }
            }
            let written = file_batch::discard(path, Seen::Print(&archive.print), &archive.bin);
            match written {
                Ok(_) => {
                    report.deleted += 1;
                    report.trashed += usize::from(archive.bin.is_trash());
                }
                Err(why) => report.faults.push(why.words(&relative)),
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn campaign(root: &Path) -> Campaign {
        let campaign = Campaign::local(uuid::Uuid::from_u128(1), "Emberfall", root);
        CampaignDocument::save_metadata(&campaign, None).unwrap();
        campaign
    }

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "fixtures and outside edits in a temporary campaign"
    )]
    fn archive_cleanup_deletes_only_the_old_files_shown_and_still_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let campaign = campaign(root);
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let cutoff = now - Duration::from_secs(30 * 86400);
        let old = cutoff - Duration::from_secs(1);
        let make = |name: &str, modified| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            file_batch::create_dated(&path, b"original", Some(modified)).unwrap();
            path
        };
        let protected = [
            "Note.md",
            "Note.md.splat-retiring",
            ".splat-path-sheet",
            "Note.splat-archive",
            "Note.md.splat-archive.0",
            "Note.md.splat-archive.01",
            "Note.md.splat-archive.1.bak",
            ".hidden/Note.md.splat-archive",
            "Other/Campaign.md",
            "Other/Note.md.splat-archive",
        ]
        .map(|name| make(name, old));
        let boundary = make("Exact.md.splat-archive", cutoff);
        let recent = make("New.md.splat-archive", now);
        let item = make("Campaign Package/Items/Wand.md.splat-archive.1", old);
        let sheet = make("Characters/D&D Beyond/Bard.md.splat-archive", old);
        let edited = make("Changed.md.splat-archive", old);
        let gone = make("Gone.md.splat-archive", old);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&recent, root.join("Link.md.splat-archive")).unwrap();
            std::os::unix::fs::symlink(root, root.join("Loop")).unwrap();
        }
        let preview = Preview::read(&campaign, 30, now).unwrap();
        assert_eq!(preview.count(), 4);
        assert!(preview.faults.is_empty());
        let mut other = campaign.clone();
        other.id = uuid::Uuid::from_u128(2);
        assert!(Preview::read(&other, 30, now).is_err());
        let other_report = Preview::read(&campaign, 30, now).unwrap().delete(&other);
        assert_eq!(other_report.deleted, 0);
        assert!(!other_report.faults.is_empty());
        let later = make("Later.md.splat-archive", old);
        fs::write(&edited, "new edit").unwrap();
        fs::remove_file(&gone).unwrap();
        let report = preview.delete(&campaign);
        assert_eq!(report.deleted, 2);
        assert!(!item.exists() && !sheet.exists());
        assert_eq!(fs::read_to_string(edited).unwrap(), "new edit");
        assert_eq!(report.faults.len(), 2);
        for name in ["Gone.md.splat-archive", "Changed.md.splat-archive"] {
            assert!(report.faults.iter().any(|error| error.contains(name)));
        }
        for path in protected.into_iter().chain([boundary, recent, later]) {
            assert_eq!(fs::read(&path).unwrap(), b"original");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "fixtures and outside edits in a temporary campaign"
    )]
    fn archive_cleanup_uses_the_previewed_trash_and_skips_a_redirected_folder() {
        use file_batch::trash::{TestTrash, set_test_trash};
        let data = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let campaign = campaign(root);
        let folder = root.join("Characters");
        fs::create_dir(&folder).unwrap();
        let kept = "Bard.md.splat-archive";
        fs::write(folder.join(kept), "sheet").unwrap();
        let removed = "Ring.md.splat-archive";
        fs::write(root.join(removed), "item").unwrap();
        set_test_trash(TestTrash {
            data: Some(data.path().to_owned()),
            top: None,
        });
        let preview = Preview::read(
            &campaign,
            7,
            SystemTime::now() + Duration::from_secs(8 * 86400),
        )
        .unwrap();
        set_test_trash(TestTrash::default());
        assert_eq!(preview.count(), 2);
        assert_eq!(preview.permanent, 0);
        let outside = data.path().join("Moved");
        fs::rename(&folder, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &folder).unwrap();
        let report = preview.delete(&campaign);
        assert_eq!(report.deleted, 1);
        assert_eq!(report.trashed, 1);
        assert_eq!(report.faults.len(), 1);
        assert_eq!(fs::read(outside.join(kept)).unwrap(), b"sheet");
        assert_eq!(
            fs::read(data.path().join("Trash/files").join(removed)).unwrap(),
            b"item"
        );
    }
}
