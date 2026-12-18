//! Content ownership, campaign selections, and independent copies.
use crate::{
    campaigns::Campaigns,
    file_act::{Wrote, save_entry, writable},
    file_batch::{Action as FileAction, Change, FileAct},
    library::{OwnerKey, note_path, note_text},
    persistence::{Campaign, Module},
};
use petgraph::graphmap::DiGraphMap;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
use splat::character::campaign_package;
pub use splat::content::patch_fields;
use splat::content::{self, Entry, Reference, uses::UseTarget};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};
use uuid::Uuid;

/// Return a useful YAML repair message and the physical line to mark.
pub fn repair_problem(path: &str, text: &str) -> (Option<String>, Option<usize>) {
    // Repair rows and editors ask on every frame, and a parse of a long note takes about 1 ms.
    static PROBLEMS: splat::memo::Memo<(Option<String>, Option<usize>)> =
        splat::memo::Memo::new(64);
    PROBLEMS.get_or(&[path.as_bytes(), text.as_bytes()], || {
        find_repair_problem(path, text)
    })
}

fn find_repair_problem(path: &str, text: &str) -> (Option<String>, Option<usize>) {
    let Some(problem) = Entry::parse(path, text).err() else {
        return (None, None);
    };
    let yaml = text
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---").map(|(yaml, _)| yaml));
    if let Some(yaml) = yaml
        && let Err(error) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(yaml)
    {
        let mut opens = Vec::new();
        for (index, line) in yaml.lines().enumerate() {
            let mut quote = None;
            for ch in line.chars() {
                if matches!(ch, '\'' | '"') {
                    if quote == Some(ch) {
                        quote = None;
                    } else if quote.is_none() {
                        quote = Some(ch);
                    }
                }
                if quote.is_some() {
                    continue;
                }
                if ch == '#' {
                    break;
                }
                match ch {
                    '[' | '{' => opens.push((ch, index + 2)),
                    ']' | '}' => {
                        opens.pop();
                    }
                    _ => {}
                }
            }
        }
        if let Some((ch, line)) = opens.first() {
            let thing = if *ch == '[' { "list" } else { "mapping" };
            return (
                Some(format!(
                    "Line {line} opens a {thing} with {ch} that never closes."
                )),
                Some(*line),
            );
        }
        if let Some(location) = error.location() {
            let line = location.line() + 1;
            return (
                Some(format!(
                    "Check the YAML on line {line}. Use a name, a colon and its value."
                )),
                Some(line),
            );
        }
    }
    (Some(problem), None)
}
/// The id a file names, also when another property cannot be read (`content::file_id`).
pub fn note_id(text: &str) -> Option<Uuid> {
    content::file_id(text).named()
}

fn note_property(text: &str, property: &str) -> Option<String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    lines
        .take_while(|line| line.trim() != "---")
        .find_map(|line| serde_yaml_ng::from_str(line.strip_prefix(property)?).ok())
}

pub const DELETED_MANIFEST: &str = "The package manifest was deleted. Entries are still available. Write it again, or restore it from a backup.";
/// One tone for a package manifest fault, in Campaign and in Library: a manifest that is on disk
/// but invalid is an error; a deleted one is a warning, because its entries stay available.
pub fn manifest_fault_tone(on_disk: bool) -> crate::design::Tone {
    if on_disk {
        crate::design::Tone::Error
    } else {
        crate::design::Tone::Warning
    }
}
pub fn package_manifest_path(module: &Module) -> String {
    match content::read_folder(&module.path) {
        Ok(folder) => manifest_path_in(&folder, module),
        Err(_) => "Package.md".into(),
    }
}

/// [`package_manifest_path`] in a folder already read.
pub(crate) fn manifest_path_in(folder: &content::Folder, module: &Module) -> String {
    if let Some(entry) = folder.entries.iter().find(|entry| entry.kind == "package") {
        return entry.path.clone();
    }
    for error in &folder.errors {
        if matches!(error.path.as_str(), "Package.md" | "Module.md")
            || folder
                .text(&error.path)
                .map(str::to_owned)
                .or_else(|| fs::read_to_string(module.path.join(&error.path)).ok())
                .is_some_and(|text| {
                    text.lines()
                        .any(|line| line.trim() == "splat_kind: package")
                })
        {
            return error.path.clone();
        }
    }
    // A name alone does not make a plain README a manifest. Empty files and
    // files with front matter or Splat fields remain repair candidates.
    for path in ["Package.md", "Module.md"] {
        let full = module.path.join(path);
        if full.exists() && !plain_package_readme(&full) {
            return path.into();
        }
    }
    ["Package.md", "Module.md"]
        .into_iter()
        .find(|path| !module.path.join(path).exists())
        .unwrap_or("Package.md")
        .into()
}

/// Plain prose belongs to the DM, even when its file has a manifest name. Front matter starts
/// the file, as the content reader requires; a `---` divider or heading underline later in the
/// prose does not make the file a manifest.
fn plain_package_readme(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| {
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let front_matter = text.starts_with("---\n") || text.trim_end() == "---";
        !text.trim().is_empty()
            && !front_matter
            && !text
                .lines()
                .any(|line| line.trim_start().starts_with("splat_"))
    })
}

/// Whether this path holds a manifest candidate, rather than a plain README.
pub(crate) fn manifest_file_exists(module: &Module, path: &str) -> bool {
    let full = module.path.join(path);
    full.exists() && !plain_package_readme(&full)
}

/// The active campaign and registration list for this frame. All file
/// results in a Library footer use the same snapshot.
#[derive(Clone, PartialEq, Eq)]
pub struct ResultScope {
    active: Option<Uuid>,
    campaign: Option<(Uuid, PathBuf)>,
    modules: crate::design::memo::Revision,
}

impl ResultScope {
    pub fn new(campaigns: &Campaigns) -> Self {
        Self {
            active: campaigns.active_id(),
            campaign: campaigns.active_campaign().map(|c| (c.id, c.path)),
            modules: campaigns.module_positions().revision(),
        }
    }

    fn owns(&self, owner: Uuid, root: &Path) -> bool {
        self.campaign
            .as_ref()
            .is_some_and(|(id, path)| *id == owner && path == root)
    }
}

/// One folder registration, shared by a repair and its Undo. Either the
/// folder or its registered ID can change independently.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct RepairKey {
    pub owner: OwnerKey,
    pub root: PathBuf,
}

impl RepairKey {
    pub fn current(&self, campaigns: &Campaigns) -> bool {
        self.current_in(campaigns, &ResultScope::new(campaigns))
    }

    pub fn current_in(&self, campaigns: &Campaigns, scope: &ResultScope) -> bool {
        match self.owner {
            OwnerKey::Campaign(id) => scope.owns(id, &self.root),
            OwnerKey::Package(id) => campaigns
                .registered_module(id)
                .is_some_and(|m| m.path == self.root),
            OwnerKey::Builtin => false,
        }
    }
}

/// The file named by a duplicate warning. Keep the ID the file claimed, even when
/// Lookup gives its row a temporary ID so it can list both copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateCopy {
    key: RepairKey,
    path: String,
    expected: Uuid,
}

impl DuplicateCopy {
    pub(crate) fn campaign(campaign: &Campaign, entry: &Entry) -> Self {
        Self {
            key: RepairKey {
                owner: OwnerKey::Campaign(campaign.id),
                root: campaign.path.clone(),
            },
            path: entry.path.clone(),
            expected: entry.id,
        }
    }

    pub(crate) fn library(note: &crate::library::Note) -> Result<Self, String> {
        let expected = note.entry.as_ref().ok_or("Repair this entry first.")?.id;
        Ok(Self {
            key: RepairKey {
                owner: note.owner.key(),
                root: note
                    .owner
                    .root()
                    .ok_or("Built-in entries are read only.")?
                    .into(),
            },
            path: note.path.clone(),
            expected,
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn root(&self) -> &Path {
        &self.key.root
    }

    pub(crate) fn check_owner(&self, campaigns: &Campaigns) -> Result<(), String> {
        self.key
            .current(campaigns)
            .then_some(())
            .ok_or_else(|| self.changed())
    }

    pub fn key(&self) -> &RepairKey {
        &self.key
    }

    pub(crate) fn changed(&self) -> String {
        format!(
            "{} is no longer the copy shown. Nothing was changed.",
            self.path
        )
    }

    /// Check the copy before the World writer is allowed to flush a draft.
    pub(crate) fn in_campaign(&self, campaign: &Campaign) -> Result<Uuid, String> {
        if self.key.owner != OwnerKey::Campaign(campaign.id) || self.key.root != campaign.path {
            return Err(self.changed());
        }
        self.entry(&crate::world::file_fault::read_note(
            &self.key.root,
            &self.path,
        )?)?;
        Ok(self.expected)
    }

    fn entry(&self, text: &str) -> Result<Entry, String> {
        Entry::parse(&self.path, text)
            .ok()
            .filter(|entry| entry.id == self.expected)
            .ok_or_else(|| self.changed())
    }

    /// Patch only the expected entry. Library also keeps the old entry for Undo.
    pub fn separate(&self, text: &str, id: Uuid) -> Result<(Entry, String), String> {
        let entry = self.entry(text)?;
        let after = separate_text(text, &entry, id)?;
        Ok((entry, after))
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn new_note_identity(text: &str, path: &str, id: Uuid) -> Result<String, String> {
    separate_text(text, &Entry::parse(path, text)?, id)
}

/// A copied note gets its file's name in the same write as its new identity.
fn separate_text(text: &str, entry: &Entry, id: Uuid) -> Result<String, String> {
    let name = Path::new(&entry.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Invalid file name.")?;
    let redirected = redirect_reference(text, entry, id)?;
    let after = patch_fields(
        &redirected,
        &[
            ("splat_id", Some(id.to_string().into())),
            ("splat_key", None),
            ("splat_name", Some(name.into())),
        ],
    )?;
    Ok(rename_first_heading(after, &entry.name, name))
}

pub(crate) fn rename_first_heading(mut after: String, old: &str, name: &str) -> String {
    let start = after.find("\n---").map_or(0, |at| at + 4);
    let mut offset = start;
    for line in after[start..].split_inclusive('\n') {
        if let Some(heading) = line.trim_end().strip_prefix("# ") {
            if heading.trim() == old {
                after.replace_range(offset..offset + line.trim_end().len(), &format!("# {name}"));
            }
            break;
        }
        offset += line.len();
    }
    after
}

/// Keep the bytes that supplied the identity. A later read can name a
/// different note at this path. The conditional batch detects that replacement.
fn copy_source(folder: &content::Folder, entry: &Entry) -> Result<String, String> {
    folder
        .text(&entry.path)
        .map(str::to_owned)
        .ok_or_else(|| format!("{} has no readable text.", entry.path))
}

/// All writes for a copied package, with one guarded Undo.
pub struct PackageCopy {
    pub module: Module,
    edits: ContentEdits,
}
impl PackageCopy {
    /// The Library cannot rewrite file identities without also checking the
    /// destination and registering the copy, or rolling that rewrite back.
    pub fn register(campaigns: &mut Campaigns, root: &Path, name: &str) -> Result<Self, String> {
        campaigns.check_package(root, None)?;
        let copy = Self::write_owner(root, name, "package")?;
        if let Err(error) = campaigns.register_module(copy.module.clone()) {
            return Err(copy.roll_back(error));
        }
        Ok(copy)
    }

    pub(crate) fn write_campaign(
        campaigns: &Campaigns,
        root: &Path,
        name: &str,
    ) -> Result<Self, String> {
        campaigns.check_copy_folder(root)?;
        Self::write_owner(root, name, "campaign")
    }

    #[cfg(any(test, feature = "test-support"))]
    fn write(root: &Path, name: &str) -> Result<Self, String> {
        Self::write_owner(root, name, "package")
    }

    fn write_owner(root: &Path, name: &str, kind: &str) -> Result<Self, String> {
        if name.trim().is_empty() || name.contains(['\n', '\r']) {
            return Err(format!("Type a {kind} name first."));
        }
        let root = root
            .canonicalize()
            .map_err(splat_content::file_fault::on_read(root))?;
        let folder = content::read_folder(&root)?;
        Self::copy_folder(root, &folder, name, kind)
    }

    fn copy_folder(
        root: PathBuf,
        folder: &content::Folder,
        name: &str,
        kind: &str,
    ) -> Result<Self, String> {
        let entries = &folder.entries;
        if let Some(error) = folder.errors.first() {
            return Err(format!(
                "Repair {} before registering this {kind}. {}",
                error.path, error.message
            ));
        }
        let mut manifests = entries.iter().filter(|e| e.kind == kind);
        let (Some(manifest), None) = (manifests.next(), manifests.next()) else {
            let manifest = if kind == "campaign" {
                "Campaign.md"
            } else {
                "Package.md"
            };
            return Err(format!("The copied folder must have one {manifest} file."));
        };
        let ids: BTreeMap<_, _> = entries
            .iter()
            .map(|e| (e.id, crate::hermetic::new_uuid()))
            .collect();
        if ids.len() != entries.len() {
            return Err("Repair duplicate identities inside this folder first.".into());
        }
        let id = ids[&manifest.id];
        let namespace = format!("package_{}", id.simple());
        let redirects = Redirects::new(entries.iter().map(|entry| (entry, ids[&entry.id])));
        let mut files = Vec::new();
        for entry in entries {
            let before = copy_source(folder, entry)?;
            let mut after = redirects.apply(&before)?;
            let mut fields = vec![
                ("splat_id", Some(ids[&entry.id].to_string().into())),
                (
                    "splat_key",
                    Some(format!("{namespace}:{}", ids[&entry.id].simple()).into()),
                ),
            ];
            if entry.kind == kind {
                fields.push(("splat_name", Some(name.trim().into())));
                fields.push(("splat_namespace", Some(namespace.clone().into())));
                if kind == "campaign" {
                    fields.push(("splat_dndbeyond_campaign_id", Some(Value::Null)));
                    fields.push(("splat_dndbeyond_campaign_name", Some(Value::Null)));
                }
            }
            after = patch_fields(&after, &fields)?;
            if entry.kind == kind {
                after = rename_first_heading(after, &entry.name, name.trim());
            }
            files.push((root.clone(), entry.path.clone(), before, after));
        }
        Ok(Self {
            module: Module {
                id,
                name: name.trim().into(),
                path: root,
            },
            edits: ContentEdits::write_batch(files, false)?,
        })
    }

    pub fn warning(&self) -> Option<&str> {
        self.edits.act().warning()
    }

    pub fn undo(&self) -> Result<Option<String>, String> {
        self.edits.undo_batch(false)
    }

    pub fn roll_back(&self, error: String) -> String {
        match self.undo() {
            Ok(None) => error,
            Ok(Some(words)) | Err(words) => format!("{error} {words}"),
        }
    }

    pub fn on_disk(&self) -> bool {
        self.edits.on_disk()
    }

    pub fn superseded(&self) -> bool {
        self.edits.act().superseded()
    }

    pub fn undo_with(&self, mut extra: Vec<FileEdit>) -> Result<ContentEdits, String> {
        extra.extend(self.edits.inverse_files()?);
        ContentEdits::write(extra)
    }

    pub fn use_in_rosters(&self, campaign: &Campaign) -> Result<ContentEdits, String> {
        let replacements = self
            .edits
            .entries()
            .map(|(_, path, before, after)| {
                Ok((Entry::parse(path, before)?, Entry::parse(path, after)?.id))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let redirects = Redirects::new(replacements.iter().map(|(old, id)| (old, *id)));
        let folder = content::read_folder(&campaign.path)?;
        if !folder.errors.is_empty() {
            return Err("Repair unreadable campaign files before changing their sources.".into());
        }
        let mut files = Vec::new();
        for entry in folder
            .entries
            .iter()
            .filter(|entry| matches!(entry.kind.as_str(), "encounter" | "encounter_group"))
        {
            let before = copy_source(&folder, entry)?;
            let after = redirects.apply(&before)?;
            if before != after {
                files.push((campaign.path.clone(), entry.path.clone(), before, after));
            }
        }
        ContentEdits::write(files)
    }
}

/// Why a kept result's Undo is blocked: a file it wrote changed after the write.
pub const UNDO_ENDED_REASON: crate::design::outcome::Sentence =
    splat::sentence!("A file changed on disk after this change. Undo is no longer available.");

/// A workflow fixture checks the bytes of a previous action.
#[cfg(any(test, feature = "test-support"))]
pub fn holds(root: &Path, path: &str, text: &str) -> bool {
    note_path(root, path)
        .ok()
        .and_then(|path| fs::read(path).ok())
        .is_some_and(|bytes| bytes == text.as_bytes())
}

/// Root, relative path, previous words and replacement words.
pub type FileEdit = (PathBuf, String, String, String);

/// Names stay relative to the content root for links and messages.
pub struct ContentEdits {
    files: Vec<(PathBuf, String)>,
    act: FileAct<String, String>,
}

impl ContentEdits {
    pub fn act(&self) -> &FileAct<String, String> {
        &self.act
    }

    pub fn on_disk(&self) -> bool {
        !self.act.superseded()
            && !self.paths_changed()
            && self.act.file_state().changed_file().is_none()
    }

    fn entries(&self) -> impl Iterator<Item = (&Path, &str, &str, &str)> {
        self.files
            .iter()
            .zip(self.act.files())
            .map(|((root, path), change)| {
                (
                    root.as_path(),
                    path.as_str(),
                    change.before.as_str(),
                    change.after.as_str(),
                )
            })
    }

    pub fn paths_changed(&self) -> bool {
        self.files
            .iter()
            .any(|(root, path)| crate::library::note_path_changed(root, path))
    }

    pub fn inverse_files(&self) -> Result<Vec<FileEdit>, String> {
        // A combined Undo builds a new batch, so check the original receipt here.
        if self.act.superseded() {
            return Err(UNDO_ENDED_REASON.as_str().to_owned());
        }
        Ok(self
            .entries()
            .map(|(root, path, before, after)| {
                (
                    root.to_owned(),
                    path.to_owned(),
                    after.to_owned(),
                    before.to_owned(),
                )
            })
            .collect())
    }

    pub fn new_identities(
        copies: &[crate::library::DuplicateEntry],
    ) -> Result<(Self, RepairKey), String> {
        let folder = copies
            .first()
            .ok_or("No entries were selected.")?
            .target()
            .key();
        let entries = copies
            .iter()
            .map(|shown| {
                let copy = shown.target();
                if copy.key() != folder {
                    return Err(copy.changed());
                }
                let before = shown.original.as_str();
                let entry = copy.entry(before)?;
                Ok((copy, before, entry, crate::hermetic::new_uuid()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let redirects = Redirects::new(entries.iter().map(|(_, _, entry, id)| (entry, *id)));
        let mut files = Vec::new();
        for (copy, before, entry, id) in entries {
            // A self-reference takes priority over another copy with the same name.
            let after = redirects.apply(&separate_text(before, &entry, id)?)?;
            files.push((
                folder.root.clone(),
                copy.path.clone(),
                before.to_owned(),
                after,
            ));
        }
        Ok((Self::write(files)?, folder.clone()))
    }

    pub fn write(files: Vec<FileEdit>) -> Result<Self, String> {
        Self::write_batch(files, true)
    }

    fn write_batch(files: Vec<FileEdit>, check_writable: bool) -> Result<Self, String> {
        let mut names = Vec::with_capacity(files.len());
        let mut changes = Vec::with_capacity(files.len());
        for (root, path, before, after) in files {
            Entry::parse(&path, &after)?;
            let file = note_path(&root, &path)?;
            if check_writable {
                writable(Some(&root), &file).map_err(|e| e.note_words(&path))?;
            }
            changes.push(Change {
                path: file,
                before,
                after,
            });
            names.push((root, path));
        }
        let act = FileAct::write_with(changes, |i| FileAction::Edit(&names[i].1))?;
        Ok(Self { files: names, act })
    }

    pub fn undo(&self) -> Result<Option<String>, String> {
        self.undo_batch(true)
    }

    fn undo_batch(&self, check_writable: bool) -> Result<Option<String>, String> {
        for (root, path) in &self.files {
            let file = note_path(root, path)?;
            if check_writable {
                writable(Some(root), &file).map_err(|e| e.note_words(path))?;
            }
        }
        self.act
            .undo_with(|i, _| FileAction::Edit(&self.files[i].1))
    }
}

pub struct ManifestWrite {
    root: PathBuf,
    path: String,
    write: Wrote,
}

impl ManifestWrite {
    pub fn act(&self) -> &FileAct<Option<String>, String> {
        self.write.act()
    }

    pub fn restore_campaign(campaign: &Campaign, path: &str, text: &str) -> Result<Self, String> {
        Self::save(&campaign.path, path, None, text)
    }

    fn save(root: &Path, path: &str, before: Option<&str>, after: &str) -> Result<Self, String> {
        #[allow(
            clippy::disallowed_methods,
            reason = "repair a campaign or package manifest"
        )]
        let (_, wrote) = save_entry(root, path, before, after)?;
        Ok(Self {
            root: root.into(),
            path: path.into(),
            write: wrote,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn write(module: &Module) -> Result<Self, String> {
        let path = package_manifest_path(module);
        let replace = manifest_file_exists(module, &path);
        Self::write_as(module, &path, replace)
    }

    pub fn write_as(module: &Module, expected_path: &str, replace: bool) -> Result<Self, String> {
        let catalogue = Catalogue::load(std::slice::from_ref(module), None)?;
        if !catalogue.manifest_problems.contains_key(&module.id) {
            return Err(format!(
                "{} is valid. No repair is needed.",
                package_manifest_path(module)
            ));
        }
        let manifest = &catalogue
            .entries
            .get(&module.id)
            .ok_or("Package details are unavailable.")?
            .entry;
        let namespace = manifest
            .fields
            .get("splat_namespace")
            .and_then(Value::as_str)
            .ok_or("Package namespace is unavailable.")?;
        let after = patch_fields(
            &note_text(&module.name, "package", Some(namespace)),
            &[("splat_id", Some(module.id.to_string().into()))],
        )?;
        let relative = package_manifest_path(module);
        if relative != expected_path {
            return Err("The package files changed. Reload before writing the manifest.".into());
        }
        let path = module.path.join(&relative);
        if plain_package_readme(&path) {
            return Err("Package.md and Module.md already contain notes. Move one note before writing the manifest again.".into());
        }
        let before = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(splat_content::file_fault::on_read(&path)(error)),
        };
        if before.is_some() != replace {
            return Err("The package files changed. Reload before writing the manifest.".into());
        }
        Self::save(&module.path, &relative, before.as_deref(), &after)
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    /// One verb for the result and its `Undo write <file>`, whether the file was missing or
    /// replaced (round 24 FF5). Round 27 FC5: it also says what the file holds now, and, when it
    /// replaced a file, that Undo puts the DM's old text back, so the DM can decide on Undo.
    pub fn message(&self) -> String {
        format!(
            "{} was written again. It now has the package’s name and ID in the current format.{}",
            self.path,
            if self.write.replaced().is_some() {
                " Undo puts your old text back."
            } else {
                ""
            }
        )
    }
    /// Whether the write replaced a file that was there. Tests only: the result says
    /// `written again` either way.
    #[cfg(any(test, feature = "test-support"))]
    pub fn replaced(&self) -> bool {
        self.write.replaced().is_some()
    }
    /// Keep the result unless a read proves that its file changed.
    pub fn on_disk(&self) -> bool {
        !self.path_changed() && self.write.act().file_state().changed_file().is_none()
    }
    pub fn path_changed(&self) -> bool {
        crate::library::note_path_changed(&self.root, &self.path)
    }
    pub fn undo(&self) -> Result<(PathBuf, Option<String>), String> {
        note_path(&self.root, &self.path)?;
        let warning = self
            .write
            .act()
            .undo_with(|_, _| FileAction::Manifest(&self.path))?;
        Ok((self.root.clone(), warning))
    }
}

/// Fixtures can set up a campaign without a live selection editor.
#[cfg(any(test, feature = "test-support"))]
pub fn use_in_campaign(
    campaign: &Campaign,
    package: Uuid,
    package_name: &str,
    entry: Option<Uuid>,
) -> Result<(), String> {
    let mut document = CampaignDocument::load(campaign)?;
    add_choice(&mut document, package, package_name, entry).map(|_| ())
}

pub struct PackageChoice {
    pub before: Vec<PackageSelection>,
    pub after: Vec<PackageSelection>,
    pub write: Wrote,
}

impl Campaigns {
    /// The only campaign another page may write choices for is the active one,
    /// while no selection draft holds its file.
    pub fn choice_campaign(&self, owner: Uuid) -> Result<Campaign, String> {
        let campaign = self
            .active_campaign()
            .filter(|active| active.id == owner)
            .ok_or("The active campaign changed. Review the package choice again.")?;
        self.check_choice()?;
        Ok(campaign)
    }

    /// A campaign copied to another folder can still have the same ID and choices.
    /// Its copy never owns results of writes to the original folder.
    pub fn original_campaign(&self, owner: Uuid, root: &Path) -> Result<(), &'static str> {
        let campaign = self
            .active_campaign()
            .filter(|active| active.id == owner)
            .ok_or("The active campaign changed. Review the package choice again.")?;
        if campaign.path != root {
            return Err("The campaign folder changed. Review the package choice again.");
        }
        Ok(())
    }

    pub fn check_choice_undo(&self, owner: Uuid, root: &Path) -> Result<(), String> {
        self.original_campaign(owner, root)?;
        self.check_choice()
    }

    pub fn choose_in_campaign(
        &self,
        owner: Uuid,
        package: Uuid,
        entry: Option<Uuid>,
    ) -> Result<ChoiceWrite, String> {
        let (mut document, module) = self.choice_document(owner, package)?;
        let write = add_choice(&mut document, module.id, &module.name, entry)?;
        Ok(ChoiceWrite {
            campaign: (document.campaign.id, document.campaign.path),
            write,
        })
    }

    /// Keep the actual selections on each side of this write. Reading the file
    /// again for Undo could capture a later edit from another program.
    pub fn choose_whole_package(
        &self,
        owner: Uuid,
        package: Uuid,
    ) -> Result<PackageChoice, String> {
        let (mut document, module) = self.choice_document(owner, package)?;
        let before = document.selections.clone();
        let write = add_choice(&mut document, module.id, &module.name, None)?;
        let after = selections_in(&document.path, &document.text)?;
        Ok(PackageChoice {
            before,
            after,
            write,
        })
    }

    fn choice_document(
        &self,
        owner: Uuid,
        package: Uuid,
    ) -> Result<(CampaignDocument, &Module), String> {
        let campaign = self.choice_campaign(owner)?;
        let module = self
            .modules()
            .iter()
            .find(|m| m.id == package)
            .ok_or("Package is no longer registered.")?;
        Ok((CampaignDocument::load(&campaign)?, module))
    }
}

/// Add new work without replacing other choices. `None` includes future entries.
fn add_choice(
    document: &mut CampaignDocument,
    package: Uuid,
    package_name: &str,
    entry: Option<Uuid>,
) -> Result<Wrote, String> {
    if let Some(selection) = document
        .selections
        .iter_mut()
        .find(|s| s.package.id == Some(package))
    {
        selection.name = Some(package_name.into());
        match (&mut selection.selection, entry) {
            (Selection::All, _) => {}
            (Selection::Selected { entries }, Some(id)) => {
                if !entries.iter().any(|e| e.id == Some(id)) {
                    entries.push(EntryRef::id(id));
                }
            }
            (selection, None) => *selection = Selection::All,
        }
    } else {
        document.selections.push(PackageSelection {
            name: Some(package_name.into()),
            package: EntryRef::id(package),
            selection: entry.map_or(Selection::All, |id| Selection::Selected {
                entries: vec![EntryRef::id(id)],
            }),
        });
    }
    document.save_wrote()
}

pub fn builtin_manifest() -> Entry {
    static BUILTIN: std::sync::OnceLock<Entry> = std::sync::OnceLock::new();
    BUILTIN
        .get_or_init(|| {
            let bytes = content::builtin::source_file("Package.md").expect("bundled manifest");
            Entry::parse(
                "Package.md",
                std::str::from_utf8(bytes).expect("UTF-8 manifest"),
            )
            .expect("valid manifest")
        })
        .clone()
}

/// Where an import can route definitions for the campaign in this folder. A campaign that cannot
/// be read has no enabled packages, so its definitions go to the campaign package, and the check
/// offers their move once it can read the campaign again.
pub fn destinations(root: &Path, modules: &[Module]) -> campaign_package::Destinations {
    let document = CampaignDocument::discover(root)
        .ok()
        .flatten()
        .and_then(|campaign| CampaignDocument::load_with_modules(&campaign, modules).ok());
    let Some(document) = document else {
        return Default::default();
    };
    if modules.is_empty() {
        return campaign_package::Destinations::new(document.campaign.id, Vec::new());
    }
    // A partial selection also enables what its entries require. A sheet's own references do not
    // count, or a note the DM deselected would stay selected by the sheet that uses it.
    let partial = document
        .selections
        .iter()
        .any(|selection| matches!(selection.selection, Selection::Selected { .. }));
    let enabled: Option<Vec<Reference>> = partial
        .then(|| Catalogue::load(modules, None).ok())
        .flatten()
        .map(|catalogue| {
            let closure = catalogue.closure(&document.selections, document.campaign.id);
            closure
                .direct
                .iter()
                .chain(closure.required.keys())
                .map(|id| Reference::Id(*id))
                .collect()
        });
    let packages = document
        .selections
        .iter()
        .filter_map(|selection| {
            let module = modules
                .iter()
                .find(|m| Some(m.id) == selection.package.id)?;
            let only = match &selection.selection {
                Selection::All => None,
                Selection::Selected { entries } => Some(enabled.clone().unwrap_or_else(|| {
                    entries
                        .iter()
                        .filter_map(|entry| entry.reference().ok())
                        .collect()
                })),
            };
            Some(campaign_package::EnabledPackage {
                id: module.id,
                name: module.name.clone(),
                path: module.path.clone(),
                only,
            })
        })
        .collect();
    campaign_package::Destinations::new(document.campaign.id, packages)
}

#[cfg(any(test, feature = "test-support"))]
pub mod reference_work {
    use std::cell::Cell;
    thread_local! {
        pub static RESOLVED: Cell<usize> = const { Cell::new(0) };
        pub static COPIED: Cell<usize> = const { Cell::new(0) };
        pub static COMPARED: Cell<usize> = const { Cell::new(0) };
        pub static ENCODED: Cell<usize> = const { Cell::new(0) };
        pub static MEMBERSHIP: Cell<usize> = const { Cell::new(0) };
    }
    pub fn take() -> [usize; 4] {
        [
            RESOLVED.replace(0),
            COPIED.replace(0),
            COMPARED.replace(0),
            ENCODED.replace(0),
        ]
    }
    pub fn encode<S: serde::Serializer>(
        id: &Option<uuid::Uuid>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        ENCODED.set(ENCODED.get() + 1);
        serde::Serialize::serialize(id, serializer)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Clone for EntryRef {
    fn clone(&self) -> Self {
        reference_work::COPIED.set(reference_work::COPIED.get() + 1);
        Self {
            id: self.id,
            key: self.key.clone(),
            link: self.link.clone(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(not(any(test, feature = "test-support")), derive(Clone))]
#[serde(deny_unknown_fields)]
pub struct EntryRef {
    #[cfg_attr(
        any(test, feature = "test-support"),
        serde(serialize_with = "reference_work::encode")
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}
impl PartialEq for EntryRef {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        reference_work::COMPARED.set(reference_work::COMPARED.get() + 1);
        if self.id.is_some() || self.key.is_some() || other.id.is_some() || other.key.is_some() {
            self.id == other.id && self.key == other.key
        } else {
            self.link == other.link
        }
    }
}
impl Eq for EntryRef {}

impl EntryRef {
    pub fn id(id: Uuid) -> Self {
        Self {
            id: Some(id),
            key: None,
            link: None,
        }
    }
    pub fn reference(&self) -> Result<Reference, String> {
        match (&self.id, &self.key) {
            (Some(id), None) if !id.is_nil() => Ok(Reference::Id(*id)),
            (None, Some(key)) if content::resource_key(key) => Ok(Reference::Key(key.clone())),
            _ => Err("A content reference needs exactly one valid UUID or key.".into()),
        }
    }
    pub fn label(&self) -> String {
        self.id
            .map(|id| id.to_string())
            .or(self.key.clone())
            .or(self.link.clone())
            .unwrap_or_default()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    All,
    Selected { entries: Vec<EntryRef> },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageSelection {
    /// Last known display name, retained if the package is removed or moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub package: EntryRef,
    pub selection: Selection,
}

impl PackageSelection {
    /// Select every entry in a package, keeping its last known name if supplied.
    pub fn all(name: Option<String>, id: Uuid) -> Self {
        Self {
            name,
            package: EntryRef::id(id),
            selection: Selection::All,
        }
    }

    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("A package that is no longer on this computer")
    }

    /// What can open this selection's entries (`UseTarget::of_entry`), with their ids: None
    /// when the catalogue does not have the package (moved or gone).
    pub fn targets(&self, catalogue: &Catalogue) -> Option<Arc<[UseTarget]>> {
        let module = catalogue
            .modules
            .iter()
            .find(|module| Some(module.id) == self.package.id)?;
        let entries: Vec<&Entry> = match &self.selection {
            Selection::Selected { entries } => entries
                .iter()
                .filter_map(|entry| catalogue.resolve(&entry.reference().ok()?).ok())
                .filter_map(|id| Some(&catalogue.entries.get(&id)?.entry))
                .collect(),
            Selection::All => module
                .entries
                .iter()
                .filter_map(|id| Some(&catalogue.entries.get(id)?.entry))
                .collect(),
        };
        let mut targets: Vec<UseTarget> = Vec::new();
        for entry in entries {
            // The campaign's copies of this entry: the load's index (`Catalogue::copies`).
            let copied: Vec<&Entry> = catalogue
                .copies
                .get(&entry.id)
                .into_iter()
                .flatten()
                .filter_map(|id| Some(&catalogue.entries.get(id)?.entry))
                .collect();
            targets.extend(UseTarget::of_entry(entry).into_iter().filter(|target| {
                // A name that a campaign copy also has opens the copy
                // (`links::campaign_copies_first`),
                // as a reader follows it: such a link is no use of this entry.
                let UseTarget::Name(name) = target else {
                    return true;
                };
                let found: Vec<Uuid> = std::iter::once(entry.id)
                    .chain(
                        copied
                            .iter()
                            .filter(|copy| content::links::names_of(copy).contains(name))
                            .map(|copy| copy.id),
                    )
                    .collect();
                let origin = |id: Uuid| (id != entry.id).then_some(entry.id);
                let own = |id: Uuid| catalogue.entries.get(&id).is_some_and(|item| item.private);
                content::links::campaign_copies_first(found, origin, own).contains(&entry.id)
            }));
        }
        targets.sort_unstable();
        targets.dedup();
        Some(targets.into())
    }

    /// The campaign's notes and files that use this selection's entries: through a reference
    /// field, a visible link or an embed, as a reader follows it (`Folder::users`). The one
    /// answer for the Remove question, its result, the unavailable package's message and the
    /// package list. It reads `files`' index for the entries' targets only, never every note.
    /// `known` is what could open the package's entries when it was last seen: the answer for
    /// a package the catalogue does not have. With neither, the answer says it is partial.
    pub fn campaign_users(
        &self,
        catalogue: &Catalogue,
        files: Option<&content::Folder>,
        known: Option<&[UseTarget]>,
    ) -> PackageUsers {
        let found = self.targets(catalogue);
        let (targets, partial): (std::borrow::Cow<[UseTarget]>, bool) = match (&found, known) {
            (Some(targets), _) => (std::borrow::Cow::Borrowed(&**targets), false),
            (None, Some(known)) => (std::borrow::Cow::Borrowed(known), false),
            // The selection names its entries by id or key; a link by name is not known.
            (None, None) => (
                match &self.selection {
                    Selection::Selected { entries } => entries
                        .iter()
                        .filter_map(|entry| Some(UseTarget::of_reference(&entry.reference().ok()?)))
                        .collect(),
                    Selection::All => Vec::new(),
                }
                .into(),
                true,
            ),
        };
        let Some(files) = files else {
            return PackageUsers {
                notes: Vec::new(),
                partial: true,
                unknown: Vec::new(),
            };
        };
        // An entry of the package is not its own user.
        let own: BTreeSet<Uuid> = targets
            .iter()
            .filter_map(|target| match target {
                UseTarget::Id(id) => Some(*id),
                _ => None,
            })
            .collect();
        let paths: BTreeSet<&str> = targets
            .iter()
            .flat_map(|target| files.users(target))
            .collect();
        let named = |path: &str| match files.note(path) {
            Some(entry) if own.contains(&entry.id) => None,
            Some(entry) if entry.kind == "campaign" => Some((None, path.to_owned())),
            Some(entry) => Some((Some(entry.id), entry.name.clone())),
            None => {
                let stem = path.trim_end_matches(".md");
                Some((None, stem.rsplit('/').next().unwrap_or(stem).to_owned()))
            }
        };
        let mut listed: Vec<_> = paths
            .into_iter()
            .filter_map(|path| Some((named(path)?, path)))
            .collect();
        listed.sort_by(|a, b| a.0.1.cmp(&b.0.1));
        for group in listed.chunk_by_mut(|a, b| a.0.1 == b.0.1) {
            if group.len() > 1 {
                for ((_, name), path) in group {
                    *name = format!("{name} · {path}");
                }
            }
        }
        let mut notes: Vec<_> = listed.into_iter().map(|(note, _)| note).collect();
        // By name, as the words list them.
        notes.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        // A note whose requirements cannot be read may use these entries too: by its file.
        let mut unknown: Vec<String> = files
            .users(&UseTarget::Anything)
            .filter(|path| named(path).is_some())
            .map(str::to_owned)
            .collect();
        unknown.sort();
        PackageUsers {
            notes,
            partial,
            unknown,
        }
    }

    pub fn unavailable_message(&self) -> String {
        if self
            .name
            .as_deref()
            .is_some_and(|name| !name.trim().is_empty())
        {
            format!("Splat cannot find {}.", self.display_name())
        } else {
            format!("{}.", self.display_name())
        }
    }
}

#[derive(Clone)]
pub struct ModuleIndex {
    pub id: Uuid,
    pub name: String,
    pub entries: Vec<Uuid>,
    /// The campaign package. It serves one campaign, so nothing can select it.
    pub private: bool,
}
#[derive(Clone)]
pub struct IndexedEntry {
    pub entry: Entry,
    pub owner: Uuid,
    pub private: bool,
}

/// The original file of an entry copied into a fight.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct RunSource {
    path: String,
    owner: String,
}

impl RunSource {
    pub fn snapshot(&self, mut entry: Entry) -> Entry {
        entry
            .fields
            .insert("splat_run_source_path".into(), self.path.clone().into());
        entry
            .fields
            .insert("splat_run_source_owner".into(), self.owner.clone().into());
        entry
    }
}
#[derive(Default)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct Catalogue {
    /// A new build, including a change to any folder, module or campaign input.
    built: crate::design::memo::Revised<()>,
    pub modules: Vec<ModuleIndex>,
    /// Current manifest names, qualified by folder only when names repeat.
    package_labels: HashMap<Uuid, String>,
    pub entries: BTreeMap<Uuid, IndexedEntry>,
    keys: BTreeMap<String, Uuid>,
    duplicate_keys: BTreeSet<String>,
    pub errors: Vec<String>,
    pub manifest_problems: BTreeMap<Uuid, String>,
    pub unreadable: BTreeMap<Uuid, UnreadableNote>,
    /// Each file of a campaign entry whose id two files claim (a sync conflict's copy), of
    /// every kind: kept apart from `entries`, which holds no entry of that id. The one keeper
    /// of such files: each reader takes its kinds (`claimed`), so a list of encounters, groups
    /// or world notes names both files in place of an entry that would vanish or of one copy.
    claimed: Vec<IndexedEntry>,
    duplicate_ids: BTreeSet<Uuid>,
    files: BTreeMap<Uuid, (PathBuf, Arc<str>)>,
    namespaces: BTreeSet<String>,
    neighbours: BTreeMap<String, String>,
    /// The campaign's notes that fail a check, as far as they were read (`Folder::broken`): what
    /// they require stays chosen, as for a valid note (#973). Never an entry of the catalogue.
    broken: Vec<Entry>,
    /// The campaign's first file of which nothing is known (`Folder::unknown`): it may need any
    /// package, so Save selections is locked while it stands. `CampaignDocument::save` asks the
    /// files again at the write.
    pub unknown_note: Option<String>,
    /// The campaign folder's reading this catalogue was built from: what its files use
    /// (`Folder::users`).
    pub campaign_files: Option<Arc<content::Folder>>,
    /// The load's one index of every entry by path, file name, key, id, name and alias: each
    /// readable link or requirement is a lookup (#1087).
    links: content::formats::Readable,
    /// The campaign's own copies, by the entry each was copied from (`links::copy_origin`):
    /// made once at the load, so a package's use targets read no other entry (#1172).
    copies: BTreeMap<Uuid, Vec<Uuid>>,
}

/// The campaign's notes that use a package's entries (`PackageSelection::campaign_users`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackageUsers {
    /// Each note or file, by name: with its id when it is an entry.
    pub notes: Vec<(Option<Uuid>, String)>,
    /// Splat cannot see all of the package's entries (it cannot find the package and never
    /// saw it), so other notes may use them too.
    pub partial: bool,
    /// The files whose requirements Splat cannot read (`UseTarget::Anything`), by path: each
    /// may use the entries.
    pub unknown: Vec<String>,
}

impl PackageUsers {
    /// No note uses the entries, as far as Splat can know.
    pub fn none(&self) -> bool {
        self.notes.is_empty() && !self.partial && self.unknown.is_empty()
    }
}

#[derive(Clone)]
pub struct UnreadableNote {
    pub path: PathBuf,
    pub word: String,
    key: Option<String>,
    /// Two files claim this identity. That fault is a warning; a file that cannot be read is an
    /// error.
    pub duplicate: bool,
}

/// A file that differs from its shared key's filename is the copy. Otherwise
/// prefer the newer file. Atomic saves can replace a file's birth time.
pub fn duplicate_repair_path(paths: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    paths.into_iter().max_by_key(|path| {
        let copied = fs::read_to_string(path)
            .ok()
            .and_then(|text| Entry::parse("note.md", &text).ok())
            .and_then(|entry| entry.key.clone())
            .is_some_and(|key| {
                let key = key.rsplit(['/', ':']).next().unwrap_or(&key);
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                let slug: String = stem
                    .to_lowercase()
                    .chars()
                    .map(|c| if c.is_alphanumeric() { c } else { '_' })
                    .collect();
                slug != key
            });
        let created = fs::metadata(path)
            .ok()
            .and_then(|meta| meta.created().or_else(|_| meta.modified()).ok());
        (copied, created, path.as_os_str().len())
    })
}
/// Names, by namespace, of the packages in folders beside the registered ones. A reference
/// holds only a namespace, so this is what lets a missing package appear under its own name.
fn neighbouring_packages(modules: &[Module]) -> BTreeMap<String, String> {
    let parents: BTreeSet<_> = modules.iter().filter_map(|m| m.path.parent()).collect();
    parents
        .into_iter()
        .filter_map(|parent| fs::read_dir(parent).ok())
        .flatten()
        .flatten()
        .filter_map(|folder| {
            let text = fs::read_to_string(folder.path().join("Package.md")).ok()?;
            let manifest = Entry::parse("Package.md", &text).ok()?;
            let namespace = manifest.fields.get("splat_namespace")?.as_str()?.to_owned();
            (manifest.kind == "package").then_some((namespace, manifest.name.clone()))
        })
        .collect()
}
/// A short list of the entries that need something, for an issue that names many of them.
fn needed_by(names: &BTreeSet<String>) -> String {
    let shown: Vec<_> = names.iter().take(3).map(String::as_str).collect();
    match names.len().saturating_sub(shown.len()) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}
/// A missing reference keeps its repair owners and raw value separate from the message.
#[derive(Default)]
pub struct MissingDependency {
    pub reference: String,
    /// The same reference, typed, so a repair finds the row that holds it.
    pub target: Option<Reference>,
    pub owners: BTreeSet<Uuid>,
    pub message: String,
    names: BTreeSet<String>,
    creature: bool,
    /// The note line of the row that links the missing member in its first owner, as the
    /// reader reads that row (`row_linking`).
    line: Option<u32>,
    /// The owner, when one entry needs it: its name heads the fault (M0044).
    owner: Option<String>,
}

/// A missing dependency as a typed fault's parts (M0044): with one owner, its name and the
/// line of the missing link in it, then what it needs and why that cannot be had.
pub struct MissingFault<'a> {
    pub place: Option<(&'a str, Option<u32>)>,
    pub cause: String,
}

impl MissingDependency {
    /// The fault's parts: `Lost Patrol · line 13: Needs a creature that is not in this
    /// campaign’s packages.`, or with several owners the whole sentence and no place.
    pub fn fault(&self) -> MissingFault<'_> {
        let Some(owner) = &self.owner else {
            return MissingFault {
                place: None,
                cause: self.message.clone(),
            };
        };
        let cause = if self.names.is_empty() {
            let kind = if self.creature {
                "a creature"
            } else {
                "an entry"
            };
            format!("Needs {kind} that is not in this campaign’s packages.")
        } else {
            let was = if self.names.len() == 1 { "was" } else { "were" };
            format!("Needs {}, which {was} deleted.", needed_by(&self.names))
        };
        MissingFault {
            place: Some((owner.as_str(), self.line)),
            cause,
        }
    }

    /// FJ6: the raw reference for Technical details, with a label that says what it is
    /// (`Missing creature id: c5d429dd-…`), so the DM knows what to search for.
    pub fn technical(&self) -> String {
        let what = if self.creature { "creature" } else { "entry" };
        let kind = match &self.target {
            Some(Reference::Id(_)) => "id",
            Some(Reference::Key(_)) => "key",
            None => "reference",
        };
        format!("Missing {what} {kind}: {}", self.reference)
    }
}

/// Read retained link text or a member's display name without exposing its reference.
fn missing_reference_context(
    value: &Value,
    reference: &Reference,
) -> Option<(Option<String>, bool)> {
    fn link_name(raw: &str) -> Option<String> {
        let name = if let Some(link) = raw.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            link.rsplit('|')
                .next()
                .unwrap_or(link)
                .split('#')
                .next()
                .unwrap_or("")
        } else if let Some(link) = raw.strip_prefix('[').and_then(|s| s.split_once("](splat:")) {
            link.0
        } else {
            raw
        }
        .trim();
        (!name.is_empty() && Uuid::parse_str(name).is_err() && !content::resource_key(name))
            .then(|| name.to_owned())
    }
    match value {
        Value::Mapping(map) => {
            let matches = match reference {
                Reference::Id(id) => map
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|raw| raw == id.to_string()),
                Reference::Key(key) => map.get("key").and_then(Value::as_str) == Some(key),
            };
            if matches {
                return Some((
                    map.get("link").and_then(Value::as_str).and_then(link_name),
                    false,
                ));
            }
            map.iter().find_map(|(key, value)| {
                let (name, creature) = missing_reference_context(value, reference)?;
                let creature = creature || matches!(key.as_str(), Some("creature" | "stat_block"));
                let name = name.or_else(|| {
                    creature
                        .then(|| {
                            map.get("overrides")?
                                .get("name")?
                                .as_str()
                                .map(str::to_owned)
                        })
                        .flatten()
                });
                Some((name, creature))
            })
        }
        Value::Sequence(values) => values
            .iter()
            .find_map(|value| missing_reference_context(value, reference)),
        _ => None,
    }
}

impl Catalogue {
    /// What the campaign's notes use, indexed the first time a page asks.
    /// Each file of a campaign entry of one of `kinds` whose id two files claim (`claimed`).
    pub fn claimed<'a>(
        &'a self,
        kinds: &'a [&'a str],
    ) -> impl Iterator<Item = &'a IndexedEntry> + 'a {
        self.claimed
            .iter()
            .filter(move |claimed| kinds.contains(&claimed.entry.kind.as_str()))
    }

    /// The world notes and creatures whose id two files claim: World and Lookup list each file.
    pub fn duplicate_world(&self) -> impl Iterator<Item = &IndexedEntry> {
        self.claimed(&["world", "creature"])
    }

    /// Run copies keep enough provenance to distinguish a removed package from a deleted file.
    pub fn run_entry(&self, id: Uuid) -> Entry {
        let entry = self.entries[&id].entry.clone();
        match self.run_source(id) {
            Some(source) => source.snapshot(entry),
            None => entry,
        }
    }

    pub fn run_source(&self, id: Uuid) -> Option<RunSource> {
        let (path, _) = self.files.get(&id)?;
        Some(RunSource {
            path: path.to_string_lossy().into_owned(),
            owner: self.package_name(self.entries[&id].owner),
        })
    }

    /// `text` is the file's text as its folder was read, when known.
    fn insert_file(
        &mut self,
        entry: Entry,
        owner: Uuid,
        private: bool,
        root: &Path,
        text: Option<Arc<str>>,
    ) -> Result<(), String> {
        let path = note_path(root, &entry.path)?;
        if self.entries.contains_key(&entry.id) || self.duplicate_ids.contains(&entry.id) {
            // A manifest-only hand repair must not remove the registered original.
            // Library loads both files and offers a named repair for each one.
            if let Some(original) = self.entries.get(&entry.id)
                && original.owner != owner
                && let Some((first, _)) = self.files.get(&entry.id)
            {
                self.errors.push(format!(
                    "These two files claim to be the same entry: {} and {}.",
                    first.display(),
                    path.display()
                ));
                return Ok(());
            }
            let first = self
                .files
                .get(&entry.id)
                .map(|(path, _)| path)
                .or_else(|| self.unreadable.get(&entry.id).map(|note| &note.path));
            let mut names: Vec<_> = first
                .into_iter()
                .chain([&path])
                .filter_map(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
            names.sort();
            let path = duplicate_repair_path(first.cloned().into_iter().chain([path])).unwrap();
            if private {
                if let Some(original) = self.entries.get(&entry.id) {
                    self.claimed.push(original.clone());
                }
                self.claimed.push(IndexedEntry {
                    entry: entry.clone(),
                    owner,
                    private,
                });
            }
            self.duplicate_ids.insert(entry.id);
            self.entries.remove(&entry.id);
            self.files.remove(&entry.id);
            self.keys.retain(|_, id| *id != entry.id);
            let word = format!(
                "These two files claim to be the same entry: {}.",
                names.join(" and ")
            );
            self.errors.push(word.clone());
            self.unreadable.insert(
                entry.id,
                UnreadableNote {
                    path,
                    word,
                    key: entry.key.clone(),
                    duplicate: true,
                },
            );
            return Ok(());
        }
        let text = match text {
            Some(text) => text,
            None => fs::read_to_string(&path)
                .map_err(splat_content::file_fault::on_read(&path))?
                .into(),
        };
        self.files.insert(entry.id, (path.clone(), text));
        self.insert(entry, owner, private)
    }

    fn remember_unreadable(
        &mut self,
        root: &Path,
        errors: &[content::Diagnostic],
        folder: &content::Folder,
    ) {
        for error in errors {
            let Ok(path) = note_path(root, &error.path) else {
                continue;
            };
            let Some(text) = folder
                .text(&error.path)
                .map(str::to_owned)
                .or_else(|| fs::read_to_string(&path).ok())
            else {
                continue;
            };
            let Some(id) = note_id(&text) else {
                continue;
            };
            let (_, line) = crate::content_workspace::repair_problem(&error.path, &text);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let line = line.map_or(String::new(), |line| format!(" (line {line})"));
            self.unreadable.insert(
                id,
                UnreadableNote {
                    key: note_property(&text, "splat_key:"),
                    word: format!("{name} cannot be read{line}"),
                    path,
                    duplicate: false,
                },
            );
        }
    }
    fn insert(&mut self, entry: Entry, owner: Uuid, private: bool) -> Result<(), String> {
        if self.entries.contains_key(&entry.id) {
            return Err(format!("Duplicate identity: {}", entry.name));
        }
        if let Some(key) = &entry.key {
            if self.keys.contains_key(key) || self.duplicate_keys.contains(key) {
                let mut paths: Vec<_> = self
                    .entries
                    .values()
                    .filter(|other| other.entry.key.as_ref() == Some(key))
                    .map(|other| {
                        self.files.get(&other.entry.id).map_or_else(
                            || other.entry.path.clone(),
                            |(path, _)| path.display().to_string(),
                        )
                    })
                    .collect();
                paths.push(self.files.get(&entry.id).map_or_else(
                    || entry.path.clone(),
                    |(path, _)| path.display().to_string(),
                ));
                self.errors.push(format!(
                    "{} share the key {key}. Choose a new identity in Library.",
                    paths.join(" and ")
                ));
                self.keys.remove(key);
                self.duplicate_keys.insert(key.clone());
            } else {
                self.keys.insert(key.clone(), entry.id);
            }
        }
        self.entries.insert(
            entry.id,
            IndexedEntry {
                entry,
                owner,
                private,
            },
        );
        Ok(())
    }
    /// The display name shared by package choices and readers. A run stores the plain name.
    pub fn package_label(&self, id: Uuid) -> String {
        self.package_labels
            .get(&id)
            .cloned()
            .unwrap_or_else(|| self.package_name(id))
    }

    /// The name of the package with this ID.
    pub fn package_name(&self, id: Uuid) -> String {
        self.modules
            .iter()
            .find(|module| module.id == id)
            .map_or_else(|| "Package".to_owned(), |module| module.name.clone())
    }
    pub fn resolve(&self, reference: &Reference) -> Result<Uuid, String> {
        self.resolved_entry(reference)
            .map(|(id, _)| id)
            .ok_or_else(|| format!("Unavailable content: {reference}"))
    }
    fn resolved_entry(&self, reference: &Reference) -> Option<(Uuid, &IndexedEntry)> {
        let id = match reference {
            Reference::Id(id) => id,
            Reference::Key(key) => self.keys.get(key)?,
        };
        Some((*id, self.entries.get(id)?))
    }
    /// The file to open for repair. Built-in entries have no file on disk.
    pub fn file_path_of(&self, id: Uuid) -> Option<&Path> {
        self.files.get(&id).map(|(path, _)| path.as_path())
    }
    /// An entry's file as it was read, to copy from.
    pub fn text_of(&self, id: Uuid) -> Option<String> {
        self.files
            .get(&id)
            .map(|(_, text)| text.to_string())
            .or_else(|| {
                content::definitions::source_file(&self.entries.get(&id)?.entry.path)
                    .map(str::to_owned)
            })
    }

    pub fn resolve_ref(&self, reference: &EntryRef) -> Result<Uuid, String> {
        #[cfg(any(test, feature = "test-support"))]
        reference_work::RESOLVED.set(reference_work::RESOLVED.get() + 1);
        if reference.id.is_none()
            && reference.key.is_none()
            && let Some(raw) = reference.link.as_deref()
        {
            return self.links.resolve(raw, |_| true);
        }
        self.resolve(&reference.reference()?)
    }

    pub fn unreadable_ref(&self, reference: &EntryRef) -> Option<&UnreadableNote> {
        reference
            .id
            .and_then(|id| self.unreadable.get(&id))
            .or_else(|| {
                let key = reference.key.as_deref()?;
                self.unreadable
                    .values()
                    .find(|note| note.key.as_deref() == Some(key))
            })
    }
    /// The package that an unresolved entry reference points into, when no such package is
    /// loaded: the creature's file may still exist, but its package is not in the campaign
    /// (issue #530).
    pub fn missing_package_of(&self, reference: &EntryRef) -> Option<String> {
        self.missing_package(&reference.reference().ok()?)
    }
    /// The package an unresolved reference points into, when no such package is loaded.
    fn missing_package(&self, reference: &Reference) -> Option<String> {
        let Reference::Key(key) = reference else {
            return None;
        };
        let (namespace, _) = key.split_once(':')?;
        (!self.namespaces.contains(namespace)).then(|| {
            self.neighbours
                .get(namespace)
                .cloned()
                .unwrap_or_else(|| namespace.to_owned())
        })
    }
    pub fn revision(&self) -> crate::design::memo::Revision {
        self.built.revision()
    }

    /// Every page builds this catalogue from the same folders, often at the same time.
    /// The last one built is reused while its inputs are unchanged.
    pub fn load(modules: &[Module], campaign: Option<&Campaign>) -> Result<Arc<Self>, String> {
        let folders = modules
            .iter()
            .map(|module| content::read_folder(&module.path))
            .chain(campaign.map(|campaign| read_campaign_folder(&campaign.path)))
            .collect();
        Self::from_folders(modules, campaign, folders)
    }

    /// The Library already has a reading of each folder. Resolve its selections
    /// against those same notes, including any errors from that read.
    pub fn from_folders(
        modules: &[Module],
        campaign: Option<&Campaign>,
        folders: Vec<Result<Arc<content::Folder>, String>>,
    ) -> Result<Arc<Self>, String> {
        type Folders = Vec<Result<Arc<content::Folder>, String>>;
        type Key = (
            Vec<Module>,
            Option<Campaign>,
            BTreeMap<String, String>,
            Folders,
        );
        // The app keeps two catalogues, one with the campaign and one without.
        // Parallel tests run many apps. Spread their folders over a bounded set of
        // locks so unrelated campaigns can load together and reuse their own work.
        const LANES: usize = if cfg!(any(test, feature = "test-support")) {
            16
        } else {
            1
        };
        type Recent = Vec<(Key, Arc<Catalogue>)>;
        static BUILT: [Mutex<Recent>; LANES] = [const { Mutex::new(Vec::new()) }; LANES];
        fn same(a: &Folders, b: &Folders) -> bool {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| match (a, b) {
                    (Ok(a), Ok(b)) => a.generation() == b.generation(),
                    (Err(a), Err(b)) => a == b,
                    _ => false,
                })
        }
        // Hash only to choose a lock. Every hit still checks all the inputs below.
        let lane = if LANES == 1 {
            0
        } else {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let folder = campaign
                .map(|c| &c.path)
                .or_else(|| modules.first().map(|m| &m.path));
            let mut hash = DefaultHasher::new();
            folder.hash(&mut hash);
            hash.finish() as usize % BUILT.len()
        };
        let mut built = BUILT[lane].lock().unwrap_or_else(PoisonError::into_inner);
        let neighbours = neighbouring_packages(modules);
        if let Some((_, catalogue)) = built.iter().find(|((m, c, n, f), _)| {
            m.as_slice() == modules
                && c.as_ref() == campaign
                && *n == neighbours
                && same(f, &folders)
        }) {
            return Ok(Arc::clone(catalogue));
        }
        let catalogue = Arc::new(Self::build(
            modules,
            campaign,
            neighbours.clone(),
            &folders,
        )?);
        // Which duplicate a repair names depends on file times, not texts. Build it again.
        if !catalogue.duplicate_ids.is_empty() {
            return Ok(catalogue);
        }
        built.retain(|((m, c, _, _), _)| !(m.as_slice() == modules && c.as_ref() == campaign));
        if built.len() >= 2 {
            built.remove(0);
        }
        built.push((
            (modules.to_vec(), campaign.cloned(), neighbours, folders),
            Arc::clone(&catalogue),
        ));
        Ok(catalogue)
    }

    // The immutable bundled package is identical in every test window. Only
    // the empty catalogue with that package can be shared across campaigns.
    fn with_builtin() -> Result<Self, String> {
        let mut result = Self {
            namespaces: BTreeSet::from(["dnd2024".to_owned()]),
            ..Self::default()
        };
        let builtin = builtin_manifest();
        let builtin_id = builtin.id;
        let definitions = content::definitions::entries()?;
        let entries = || content::builtin::entries().iter().chain(definitions);
        let ids = entries().map(|e| e.id).collect();
        for entry in entries() {
            result.insert(entry.clone(), builtin_id, false)?;
        }
        result.modules.push(ModuleIndex {
            id: builtin_id,
            name: "D&D 2024 · SRD 5.2.1".into(),
            entries: ids,
            private: false,
        });
        Ok(result)
    }

    /// `folders` are the modules' folders as read, then the campaign's.
    fn build(
        modules: &[Module],
        campaign: Option<&Campaign>,
        neighbours: BTreeMap<String, String>,
        folders: &[Result<Arc<content::Folder>, String>],
    ) -> Result<Self, String> {
        #[cfg(any(test, feature = "test-support"))]
        let mut result = {
            static BUILTIN: std::sync::OnceLock<Result<Catalogue, String>> =
                std::sync::OnceLock::new();
            BUILTIN.get_or_init(Self::with_builtin).clone()?
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let mut result = Self::with_builtin()?;
        result.built = Default::default();
        result.neighbours = neighbours;
        result.campaign_files = campaign
            .and(folders.last())
            .and_then(|read| read.as_ref().ok().cloned());
        for (module, read) in modules.iter().zip(folders) {
            let (mut entries, errors, folder) = match read {
                Ok(folder) => (folder.entries.clone(), folder.errors.clone(), folder),
                Err(e) => {
                    result.errors.push(format!("{}: {e}", module.name));
                    continue;
                }
            };
            let manifest_path = manifest_path_in(folder, module);
            if !entries
                .iter()
                .any(|entry| entry.kind == "package" && entry.id == module.id)
                && module.path.is_dir()
            {
                let problem = if let Some(text) = folder
                    .text(&manifest_path)
                    .map(str::to_owned)
                    .or_else(|| fs::read_to_string(module.path.join(&manifest_path)).ok())
                    .filter(|_| manifest_file_exists(module, &manifest_path))
                {
                    let (_, line) = crate::content_workspace::repair_problem(&manifest_path, &text);
                    format!(
                        "{manifest_path} {}{}",
                        if Entry::parse(&manifest_path, &text).is_ok() {
                            "has another identity"
                        } else {
                            "cannot be read"
                        },
                        line.map_or(String::new(), |line| format!(" (line {line})"))
                    )
                } else if manifest_file_exists(module, &manifest_path) {
                    format!("{manifest_path} cannot be read")
                } else {
                    DELETED_MANIFEST.into()
                };
                result.manifest_problems.insert(module.id, problem.clone());
                result.errors.push(format!(
                    "{}: {problem}{}",
                    module.name,
                    if problem == DELETED_MANIFEST {
                        ""
                    } else {
                        ". Entries are still available."
                    }
                ));
                // The registration keeps ownership while the on-disk manifest is repaired.
                // The repair action can write these registered details again.
                let namespace = entries
                    .iter()
                    .filter_map(|entry| entry.key.as_deref())
                    .find_map(|key| {
                        key.split_once(':')
                            .map(|(namespace, _)| namespace.to_owned())
                    })
                    .unwrap_or_else(|| format!("recovery_{}", module.id.simple()));
                let mut manifest = builtin_manifest();
                entries.retain(|entry| entry.kind != "package");
                manifest.path = manifest_path;
                manifest.id = module.id;
                manifest.key = None;
                manifest.name = module.name.clone();
                manifest
                    .fields
                    .insert("splat_namespace".into(), namespace.into());
                manifest.body = Default::default();
                entries.push(manifest);
            }
            result.remember_unreadable(&module.path, &errors, folder);
            result.errors.extend(
                errors
                    .into_iter()
                    .map(|e| format!("{} / {}: {}", module.name, e.path, e.message)),
            );
            let manifests: Vec<_> = entries.iter().filter(|e| e.kind == "package").collect();
            if manifests.len() != 1
                || manifests[0].id != module.id
                || entries.iter().any(|e| e.kind == "campaign")
            {
                result.errors.push(format!(
                    "{}: package identity or ownership does not match its registration.",
                    module.name
                ));
                continue;
            }
            let ns = manifests[0]
                .fields
                .get("splat_namespace")
                .and_then(Value::as_str)
                .ok_or("Missing package namespace")?;
            if !result.namespaces.insert(ns.to_owned()) {
                result.errors.push(format!(
                    "Duplicate package namespace: {ns}. Choose a new identity in Library."
                ));
            }
            let ids = entries.iter().map(|e| e.id).collect();
            let name = manifests[0].name.clone();
            for entry in entries {
                if entry.kind == "package" && result.manifest_problems.contains_key(&module.id) {
                    result.insert(entry, module.id, false)?;
                } else {
                    let text = folder.shared_text(&entry.path);
                    result.insert_file(entry, module.id, false, &module.path, text)?;
                }
            }
            result.modules.push(ModuleIndex {
                id: module.id,
                name,
                entries: ids,
                private: false,
            });
        }
        // Include unavailable registrations in the same naming pass as loaded packages.
        let names: HashMap<_, _> = result
            .modules
            .iter()
            .map(|m| (m.id, m.name.as_str()))
            .collect();
        let labels = crate::campaigns::folder_labels(modules.iter().map(|folder| {
            let name = names.get(&folder.id).copied().unwrap_or(&folder.name);
            (name, folder.path.as_path())
        }));
        result.package_labels = modules.iter().map(|m| m.id).zip(labels).collect();
        if let Some(campaign) = campaign {
            let folder = folders[modules.len()].clone()?;
            let (entries, errors) = (folder.entries.clone(), folder.errors.clone());
            result.remember_unreadable(&campaign.path, &errors, &folder);
            result.broken = folder.broken().cloned().collect();
            result.unknown_note = folder.may_require_anything().map(str::to_owned);
            result.errors.extend(
                errors
                    .into_iter()
                    .map(|e| format!("{}: {}", e.path, e.message)),
            );
            let manifest = entries
                .iter()
                .find(|entry| campaign_package::is_manifest(entry))
                .map(|entry| (entry.id, entry.name.clone()));
            let mut package_entries = Vec::new();
            for entry in entries {
                if entry.kind == "package" && !campaign_package::is_manifest(&entry) {
                    return Err("A campaign cannot contain a shared package manifest.".into());
                }
                if entry.kind == "campaign" && entry.id != campaign.id {
                    return Err(format!(
                        "Campaign.md in {} has a different ID from “{}” in Settings. Check that this is the right folder and restore the campaign’s own Campaign.md before trying again.",
                        campaign.path.display(),
                        campaign.name
                    ));
                }
                if entry.kind == "campaign" {
                    let ns = entry
                        .fields
                        .get("splat_namespace")
                        .and_then(Value::as_str)
                        .ok_or("Missing campaign namespace")?;
                    if !result.namespaces.insert(ns.into()) {
                        return Err(format!("Duplicate owner namespace: {ns}"));
                    }
                }
                // The campaign package is private to this campaign, like its other notes.
                let package = manifest
                    .as_ref()
                    .filter(|_| campaign_package::in_folder(&entry.path))
                    .map(|(id, _)| *id);
                package_entries.extend(package.map(|_| entry.id));
                let text = folder.shared_text(&entry.path);
                result.insert_file(
                    entry,
                    package.unwrap_or(campaign.id),
                    true,
                    &campaign.path,
                    text,
                )?;
            }
            if let Some((id, name)) = manifest {
                result.modules.push(ModuleIndex {
                    id,
                    name,
                    entries: package_entries,
                    private: true,
                });
            }
        }
        // One index for the load: each link is a lookup, not a read of every entry (#1087).
        let readable = content::formats::Readable::new(result.entries.values().map(|e| &e.entry));
        for indexed in result.entries.values_mut() {
            let source = result
                .files
                .get(&indexed.entry.id)
                .map_or("", |(_, source)| source.as_ref());
            content::list_formats::resolve(&mut indexed.entry, &readable, source);
            if indexed.entry.kind == "campaign" {
                use content::list_formats::{
                    PackageLine, package_line, package_section_lines, package_task,
                };
                for line in package_section_lines(source) {
                    // The reader already flagged malformed tasks. Resolve names even on disabled ones.
                    if let PackageLine::Item(item) = package_line(&line.value)
                        && let Ok((_, name, "")) = package_task(item)
                        && readable.resolve(name, |e| e.kind == "package").is_err()
                    {
                        indexed.entry.flags.push(content::layout::Flag::new(
                            line.line,
                            "Package name not found or ambiguous".into(),
                        ));
                    }
                }
            }
            // A mutable read expands all the packed fields. Leave resolved entries shared.
            if !indexed
                .entry
                .fields
                .get("splat_requires")
                .and_then(Value::as_sequence)
                .is_some_and(|values| values.iter().any(Value::is_string))
            {
                continue;
            }
            let entry = &mut *indexed.entry;
            let mut line = None;
            if let Some(values) = entry
                .fields
                .get_mut("splat_requires")
                .and_then(Value::as_sequence_mut)
            {
                for value in values {
                    let Some(raw) = value.as_str() else { continue };
                    match readable.resolve(raw, |_| true) {
                        Ok(id) => {
                            *value = serde_yaml_ng::to_value(EntryRef::id(id))
                                .map_err(|e| e.to_string())?
                        }
                        Err(message) => {
                            let line = *line.get_or_insert_with(|| {
                                source
                                    .lines()
                                    .position(|line| line.contains("splat_requires:"))
                                    .map_or(1, |at| at + 1)
                            });
                            entry.flags.push(content::layout::Flag::new(line, message));
                        }
                    }
                }
            }
        }
        result.links = readable;
        let mut copies: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
        for copy in result.entries.values().filter(|item| item.private) {
            if let Some(origin) = content::links::copy_origin(&copy.entry)
                && let Ok(origin) = result.resolve(&origin)
            {
                copies.entry(origin).or_default().push(copy.entry.id);
            }
        }
        result.copies = copies;
        Ok(result)
    }
    /// The load's one index of every entry, for readable links and requirements.
    pub fn links(&self) -> &content::formats::Readable {
        &self.links
    }
    /// A whole-package task names the package, without any individual
    /// entries for the note use index to find.
    pub fn package_selection_path(&self, package: Uuid) -> Option<&str> {
        let manifest = self
            .campaign_files
            .as_ref()?
            .entries
            .iter()
            .find(|e| e.kind == "campaign")?;
        selections_of(manifest)
            .ok()?
            .iter()
            .any(|selection| {
                selection.package.id == Some(package)
                    || self.resolve_ref(&selection.package).ok() == Some(package)
            })
            .then_some(&manifest.path)
    }

    pub fn selectable(&self, id: Uuid) -> bool {
        self.entries
            .get(&id)
            .is_some_and(|e| !["package", "reference", "campaign"].contains(&e.entry.kind.as_str()))
    }
    pub fn closure(&self, selections: &[PackageSelection], campaign: Uuid) -> Closure {
        let mut result = Closure::default();
        for selection in selections {
            let module = match self
                .resolve_ref(&selection.package)
                .ok()
                .and_then(|id| self.modules.iter().find(|m| m.id == id))
            {
                Some(module) => module,
                None => {
                    result.errors.push(format!(
                        "Selected package unavailable: {}",
                        selection.display_name()
                    ));
                    continue;
                }
            };
            match &selection.selection {
                Selection::All => {
                    for &id in &module.entries {
                        if self.entries.contains_key(&id) {
                            result.direct.insert(id);
                        } else if let Some(note) = self.unreadable.get(&id)
                            && !result.errors.contains(&note.word)
                        {
                            result.errors.push(note.word.clone());
                        }
                    }
                }
                Selection::Selected { entries } => {
                    for reference in entries {
                        match self.resolve_ref(reference) {
                            Ok(id) if self.entries[&id].owner == module.id => {
                                result.direct.insert(id);
                            }
                            _ => result.errors.push(format!(
                                "Selected entry unavailable in {}: {}",
                                module.name,
                                reference.label()
                            )),
                        }
                    }
                }
            }
        }
        let mut queue: VecDeque<_> = result.direct.iter().copied().collect();
        // A broken note keeps what it requires chosen, by its name and file. Its own faults are
        // its repair's to say; a note whose requirements cannot be read blocks Save instead.
        for entry in &self.broken {
            let content::Requirements::Known(references) = content::required_references(entry)
            else {
                continue;
            };
            for (dep, _) in references.iter().filter_map(|r| self.resolved_entry(r)) {
                let reason = format!("{} ({})", entry.name, entry.path);
                result.broken.entry(dep).or_default().insert(reason.clone());
                result.require(dep, None, &mut queue, || reason);
            }
        }
        queue.extend(
            self.entries
                .iter()
                .filter(|(_, e)| e.private && e.owner == campaign)
                .map(|(id, _)| *id),
        );
        // Only the campaign's own entries can be queued twice, as both roots and dependencies.
        let mut visited_private = HashSet::new();
        let mut groups = DiGraphMap::new();
        result.selection_errors = result.errors.len();
        while let Some(id) = queue.pop_front() {
            let entry = &self.entries[&id];
            if entry.private && !visited_private.insert(id) {
                continue;
            }
            let edges = self.edges(id);
            if entry.entry.kind == "rule_group" {
                groups.extend(edges.groups(self).map(|target| (id, target)));
            }
            for dep in edges.targets {
                result.require(dep, Some(id), &mut queue, || entry.entry.name.clone());
            }
            if !edges.faults.is_empty() {
                result.faults.insert(id, edges.faults);
            }
        }
        self.describe_faults(&mut result, selections::cycles(&groups).next().is_some());
        result
    }

    fn edges(&self, id: Uuid) -> Edges {
        let entry = &self.entries[&id];
        let mut edges = Edges::default();
        match content::required_references(&entry.entry) {
            content::Requirements::Unknown(e) => {
                edges
                    .faults
                    .push(LinkFault::Invalid(format!("{}: {e}", entry.entry.name)));
            }
            content::Requirements::Known(refs) => {
                for reference in refs {
                    match self.resolved_entry(&reference) {
                        Some((_, target)) if !entry.private && target.private => {
                            edges.faults.push(LinkFault::Invalid(format!(
                                "{} requires private campaign content: {}",
                                entry.entry.name, target.entry.name
                            )));
                        }
                        Some((dep, _)) => {
                            edges.targets.insert(dep);
                        }
                        None => edges.faults.push(match self.missing_package(&reference) {
                            Some(package) => LinkFault::Package(package.to_owned()),
                            None => LinkFault::Entry(reference),
                        }),
                    }
                }
            }
        }
        edges
    }

    fn describe_faults(&self, result: &mut Closure, cycle: bool) {
        result.errors.truncate(result.selection_errors);
        result.missing_dependencies.clear();
        let mut missing_packages = BTreeSet::new();
        let mut missing_entries = BTreeMap::<String, MissingDependency>::new();
        for (&id, faults) in &result.faults {
            let entry = &self.entries[&id].entry;
            for fault in faults {
                let reference = match fault {
                    LinkFault::Invalid(words) => {
                        result.errors.push(words.clone());
                        continue;
                    }
                    LinkFault::Package(package) => {
                        missing_packages.insert(package);
                        continue;
                    }
                    LinkFault::Entry(reference) => reference,
                };
                let issue = missing_entries.entry(reference.to_string()).or_default();
                issue.owners.insert(id);
                issue.target.get_or_insert_with(|| reference.clone());
                if issue.line.is_none() {
                    issue.line = content::list_formats::row_linking(entry, reference)
                        .and_then(|line| u32::try_from(line).ok());
                }
                if let Some((name, creature)) = entry
                    .fields
                    .values()
                    .find_map(|value| missing_reference_context(value, reference))
                {
                    issue.names.extend(name);
                    issue.creature |= creature;
                }
            }
        }
        result.errors.extend(
            missing_packages
                .iter()
                .map(|package| format!("Package not found: {package}")),
        );
        for (reference, mut issue) in missing_entries {
            let owners = issue
                .owners
                .iter()
                .map(|id| self.entries[id].entry.name.clone())
                .collect();
            let owners = needed_by(&owners);
            let needs = if issue.owners.len() == 1 {
                "needs"
            } else {
                "need"
            };
            issue.message = if issue.names.is_empty() {
                let kind = if issue.creature {
                    "a creature"
                } else {
                    "an entry"
                };
                format!("{owners} {needs} {kind} that cannot be found.")
            } else {
                let names = needed_by(&issue.names);
                let was = if issue.names.len() == 1 {
                    "was"
                } else {
                    "were"
                };
                format!("{owners} {needs} {names}, which {was} deleted.")
            };
            if let [only] = issue.owners.iter().collect::<Vec<_>>()[..] {
                issue.owner = Some(self.entries[only].entry.name.clone());
            } else {
                // The line is only one owner's.
                issue.line = None;
            }
            issue.reference = reference;
            result.errors.push(issue.message.clone());
            result.missing_dependencies.push(issue);
        }
        if cycle {
            result
                .errors
                .push("Rule-group dependency cycle. Repair the group references.".into());
        }
    }
}

#[derive(Clone)]
enum LinkFault {
    Invalid(String),
    Package(String),
    Entry(Reference),
}

#[derive(Default)]
struct Edges {
    targets: BTreeSet<Uuid>,
    faults: Vec<LinkFault>,
}

impl Edges {
    fn groups<'a>(&'a self, catalogue: &'a Catalogue) -> impl Iterator<Item = Uuid> + 'a {
        self.targets
            .iter()
            .copied()
            .filter(|id| catalogue.entries[id].entry.kind == "rule_group")
    }
}

#[derive(Default)]
pub struct Closure {
    selection_errors: usize,
    faults: BTreeMap<Uuid, Vec<LinkFault>>,
    broken: HashMap<Uuid, BTreeSet<String>>,
    pub missing_dependencies: Vec<MissingDependency>,
    pub direct: BTreeSet<Uuid>,
    pub required: BTreeMap<Uuid, BTreeSet<String>>,
    /// Sources by identity, even when a direct choice also includes the target.
    /// A broken file can require an entry without being openable in Lookup.
    pub users: BTreeMap<Uuid, BTreeSet<Uuid>>,
    pub errors: Vec<String>,
}

impl Closure {
    // The direct entries start the queue. Add each other dependency at its first
    // mention, but keep every reason it was needed.
    fn require(
        &mut self,
        id: Uuid,
        owner: Option<Uuid>,
        queue: &mut VecDeque<Uuid>,
        reason: impl FnOnce() -> String,
    ) {
        self.users.entry(id).or_default().extend(owner);
        if !self.direct.contains(&id) {
            self.required
                .entry(id)
                .or_insert_with(|| {
                    queue.push_back(id);
                    BTreeSet::new()
                })
                .insert(reason());
        }
    }
}

/// The campaign's folder as a load reads it. Saved formats advance once: the load converts each
/// spell or encounter with a former layout (`splat_campaign::former`), then
/// reads the folder again after a conversion or refusal. A note that does not convert stays as it is, a
/// wrong file that its own flag names.
pub fn read_campaign_folder(root: &Path) -> Result<Arc<content::Folder>, String> {
    finish_campaign_read(root, content::read_folder(root)?)
}

fn finish_campaign_read(
    root: &Path,
    folder: Arc<content::Folder>,
) -> Result<Arc<content::Folder>, String> {
    let converted = splat_campaign::former::convert(root, &folder);
    // Another page may have converted the file first, so even a refused
    // write can mean this reading still has the old layout.
    if converted.changed > 0 || !converted.kept.is_empty() {
        content::read_folder(root)
    } else {
        Ok(folder)
    }
}

fn campaign_manifest(root: &Path, expected: Option<Uuid>) -> Result<Option<Entry>, String> {
    let folder = content::read_folder(root)?;
    campaign_manifest_in(&folder, expected)
}

fn campaign_manifest_in(
    folder: &content::Folder,
    expected: Option<Uuid>,
) -> Result<Option<Entry>, String> {
    let (entries, errors) = (&folder.entries, &folder.errors);
    if !errors.is_empty() && !entries.iter().any(|e| e.kind == "campaign") {
        return Err(errors
            .iter()
            .map(|error| format!("{}: {}", error.path, error.message))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    if entries
        .iter()
        .any(|e| e.kind == "package" && !campaign_package::is_manifest(e))
    {
        return Err("A campaign folder cannot contain a package manifest.".into());
    }
    let mut manifests: Vec<_> = entries
        .iter()
        .filter(|e| e.kind == "campaign")
        .cloned()
        .collect();
    if manifests.len() > 1 {
        let matching: Vec<_> = manifests
            .iter()
            .filter(|entry| Some(entry.id) == expected)
            .collect();
        if matching.len() == 1 {
            return Ok(Some(matching[0].clone()));
        }
        return Err(format!(
            "A campaign needs exactly one manifest: {}.",
            manifests
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(manifests.pop())
}

fn campaign_metadata(entry: &Entry, mut campaign: Campaign) -> Result<Campaign, String> {
    campaign.name = entry.name.clone();
    for (field, target) in [
        (
            "splat_dndbeyond_campaign_id",
            &mut campaign.dndbeyond_campaign_id,
        ),
        (
            "splat_dndbeyond_campaign_name",
            &mut campaign.dndbeyond_campaign_name,
        ),
    ] {
        if let Some(value) = entry.fields.get(field) {
            *target = serde_yaml_ng::from_value(value.clone())
                .map_err(|_| format!("Invalid {field}."))?;
        }
    }
    if let Some(id) = &mut campaign.dndbeyond_campaign_id {
        *id = id
            .parse::<u64>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or("Invalid D&D Beyond campaign ID.")?
            .to_string();
    }
    Ok(campaign)
}

#[path = "content_workspace/selections.rs"]
mod selections;
pub use selections::{Dependencies, WorkingChoices};

pub struct CampaignDocument {
    pub campaign: Campaign,
    pub path: String,
    pub baseline: Option<String>,
    pub text: String,
    pub selections: Vec<PackageSelection>,
    // A choice made by name cannot gain an id that another task already has.
    keep_by_name: BTreeMap<Uuid, String>,
    // A named task can start matching an already chosen id after a folder change.
    // The explicit choice alone grants access. Keep its companion until deselection.
    companions: BTreeMap<String, Uuid>,
    // Keep these tasks on disk, out of the choices that can enable a module or enter a draft.
    unresolved: Vec<PackageSelection>,
}

/// A whole-package choice includes future notes without a campaign write. Check the
/// file that supplied that choice before creating such a note, even when it is a copy.
#[derive(Default)]
pub struct WholePackages {
    ids: HashSet<Uuid>,
    campaign: Option<Uuid>,
    path: String,
    text: String,
}

pub enum EntryUse {
    Active(Uuid, Option<ChoiceWrite>),
    Elsewhere,
    ChoiceFailed(Uuid, String),
}

impl WholePackages {
    pub fn contains(&self, package: &Uuid) -> bool {
        self.ids.contains(package)
    }

    /// The form and the writer use the same rule. A whole package never
    /// needs a campaign write, even when the previous destination was unticked.
    pub fn blocked(
        &self,
        owner: OwnerKey,
        choose: bool,
        campaigns: &Campaigns,
    ) -> Option<&'static str> {
        match owner {
            OwnerKey::Package(id) if choose && !self.contains(&id) => campaigns.selection_block(),
            _ => None,
        }
    }

    /// Check before writing any note. A campaign write can still fail afterwards,
    /// so return that failure with the saved note, never as a failed creation.
    pub fn create<T>(
        &self,
        owner: OwnerKey,
        choose: bool,
        campaigns: &Campaigns,
        write: impl FnOnce() -> Result<(Entry, T), String>,
    ) -> Result<((Entry, T), EntryUse), String> {
        if let Some(reason) = self.blocked(owner, choose, campaigns) {
            return Err(reason.into());
        }
        let active = campaigns.active_campaign();
        if matches!(owner, OwnerKey::Package(_))
            && self.campaign.is_some()
            && self.campaign != active.as_ref().map(|c| c.id)
        {
            return Err("The active campaign changed. Review the package choice again.".into());
        }
        let availability = match (owner, active) {
            (OwnerKey::Package(package), Some(campaign)) if self.contains(&package) => {
                self.check(&campaign)?;
                EntryUse::Active(campaign.id, None)
            }
            (OwnerKey::Package(package), Some(campaign)) if choose => {
                let entry = write()?;
                let used =
                    match campaigns.choose_in_campaign(campaign.id, package, Some(entry.0.id)) {
                        Ok(choice) => EntryUse::Active(campaign.id, Some(choice)),
                        Err(error) => EntryUse::ChoiceFailed(campaign.id, error),
                    };
                return Ok((entry, used));
            }
            (OwnerKey::Campaign(id), Some(active)) if id == active.id => EntryUse::Active(id, None),
            (OwnerKey::Campaign(_) | OwnerKey::Package(_), _) => EntryUse::Elsewhere,
            (OwnerKey::Builtin, _) => return Err("Choose a writable destination.".into()),
        };
        Ok((write()?, availability))
    }

    fn check(&self, campaign: &Campaign) -> Result<(), String> {
        let path = campaign.path.join(&self.path);
        let current = fs::read(&path).map_err(splat_content::file_fault::on_read(&path))?;
        if current != self.text.as_bytes() {
            return Err(format!(
                "{} changed on disk. Review the package choice again.",
                self.path
            ));
        }
        Ok(())
    }
}

impl CampaignDocument {
    pub fn discover(root: &Path) -> Result<Option<Campaign>, String> {
        let root = root
            .canonicalize()
            .map_err(splat_content::file_fault::on_read(root))?;
        campaign_manifest(&root, None)?
            .map(|entry| {
                campaign_metadata(&entry, Campaign::local(entry.id, entry.name.clone(), root))
            })
            .transpose()
    }

    pub fn reload_metadata(campaign: &mut Campaign) -> Result<(), String> {
        if !campaign.path.exists() {
            return Ok(());
        }
        let document = Self::load(campaign)?;
        let entry = Entry::parse(&document.path, &document.text)?;
        *campaign = campaign_metadata(&entry, campaign.clone())?;
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn save_metadata(campaign: &Campaign, previous: Option<&Campaign>) -> Result<(), String> {
        use crate::file_batch::Applied;
        match crate::file_batch::apply(&[Self::metadata_change(campaign, previous)?]) {
            Applied::Done | Applied::Unsynced(_) => Ok(()),
            Applied::Refused(words) | Applied::NeedsRepair(words) => Err(words),
        }
    }

    pub(crate) fn metadata_change(
        campaign: &Campaign,
        previous: Option<&Campaign>,
    ) -> Result<crate::file_batch::Change, String> {
        let document = if previous.is_none()
            && campaign_manifest(&campaign.path, Some(campaign.id))?.is_none()
        {
            Self::new(campaign)?
        } else {
            Self::load(campaign)?
        };
        let entry = Entry::parse(&document.path, &document.text)?;
        if document.baseline.is_some()
            && entry.fields.contains_key("splat_dndbeyond_campaign_id")
            && entry.fields.contains_key("splat_dndbeyond_campaign_name")
            && campaign_metadata(&entry, campaign.clone())? == *campaign
        {
            return Ok(crate::file_batch::Change::text(
                note_path(&campaign.path, &document.path)?,
                document.baseline.as_deref(),
                Some(&document.text),
            ));
        }
        if let Some(previous) = previous
            && entry.fields.contains_key("splat_dndbeyond_campaign_id")
            && campaign_metadata(&entry, previous.clone())? != *previous
        {
            return Err("Campaign settings changed on disk. Reload before saving.".into());
        }
        let text = content::formats::patch_model(
            &document.text,
            &[
                ("splat_name", Some(campaign.name.clone().into())),
                (
                    "splat_dndbeyond_campaign_id",
                    Some(
                        serde_yaml_ng::to_value(&campaign.dndbeyond_campaign_id)
                            .map_err(|e| e.to_string())?,
                    ),
                ),
                (
                    "splat_dndbeyond_campaign_name",
                    Some(
                        serde_yaml_ng::to_value(&campaign.dndbeyond_campaign_name)
                            .map_err(|e| e.to_string())?,
                    ),
                ),
            ],
        )?;
        Ok(crate::file_batch::Change::text(
            note_path(&campaign.path, &document.path)?,
            document.baseline.as_deref(),
            Some(&text),
        ))
    }

    /// Only a new campaign or an explicit repair may start with defaults.
    pub fn new(campaign: &Campaign) -> Result<Self, String> {
        let text = note_text(
            &campaign.name,
            "campaign",
            Some(&format!("campaign_{}", campaign.id.simple())),
        );
        let text = content::formats::patch_model(
            &text,
            &[
                ("splat_id", Some(campaign.id.to_string().into())),
                (
                    "splat_packages",
                    Some(
                        serde_yaml_ng::to_value(vec![PackageSelection::all(
                            Some(builtin_manifest().name.clone()),
                            builtin_manifest().id,
                        )])
                        .map_err(|e| e.to_string())?,
                    ),
                ),
            ],
        )?;
        let selections = serde_yaml_ng::from_value(
            Entry::parse("Campaign.md", &text)?.fields["splat_packages"].clone(),
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            campaign: campaign.clone(),
            path: "Campaign.md".into(),
            baseline: None,
            text,
            selections,
            keep_by_name: BTreeMap::new(),
            companions: BTreeMap::new(),
            unresolved: Vec::new(),
        })
    }

    pub fn load(campaign: &Campaign) -> Result<Self, String> {
        let folder = content::read_folder(&campaign.path)?;
        Self::from_folder(campaign, &folder)
    }

    pub(crate) fn from_folder(
        campaign: &Campaign,
        folder: &content::Folder,
    ) -> Result<Self, String> {
        let (path, baseline, text) = if let Some(manifest) =
            campaign_manifest_in(folder, Some(campaign.id))?
        {
            if manifest.id != campaign.id {
                return Err(format!(
                    "Campaign “{}” does not match its folder. Settings has ID {}, but {} in {} has ID {}. Correct the ID or folder in settings.json, then reload.",
                    campaign.name,
                    campaign.id,
                    manifest.path,
                    campaign.path.display(),
                    manifest.id,
                ));
            }
            let text =
                fs::read_to_string(note_path(&campaign.path, &manifest.path)?).map_err(|e| {
                    splat_content::file_fault::FileFault::read(&manifest.path, &e).message()
                })?;
            (manifest.path.clone(), Some(text.clone()), text)
        } else {
            return Err(
                "Campaign.md is missing. Write Campaign.md again, or restore it from a backup."
                    .into(),
            );
        };
        let selections = selections_in(&path, &text)?;
        let mut seen = BTreeSet::new();
        for selection in &selections {
            if selection.package.link.is_none() {
                selection.package.reference()?;
            }
            if !seen.insert(selection.package.label()) {
                return Err("Duplicate package selection.".into());
            }
            if let Selection::Selected { entries } = &selection.selection {
                for entry in entries {
                    if entry.link.is_none() {
                        entry.reference()?;
                    }
                }
            }
        }
        Ok(Self {
            campaign: campaign.clone(),
            path,
            baseline,
            text,
            selections,
            keep_by_name: BTreeMap::new(),
            companions: BTreeMap::new(),
            unresolved: Vec::new(),
        })
    }
    /// Every entry includes future notes only when the package itself was selected.
    pub fn whole_packages(self, catalogue: &Catalogue) -> WholePackages {
        let ids = self
            .selections
            .iter()
            .filter(|choice| choice.selection == Selection::All)
            .filter_map(|choice| catalogue.resolve_ref(&choice.package).ok())
            .collect();
        WholePackages {
            ids,
            campaign: Some(self.campaign.id),
            path: self.path,
            text: self.text,
        }
    }

    pub fn load_with_modules(campaign: &Campaign, modules: &[Module]) -> Result<Self, String> {
        let mut document = Self::load(campaign)?;
        document.resolve_packages(modules);
        Ok(document)
    }
    fn resolve_packages(&mut self, modules: &[Module]) {
        let explicit: BTreeSet<_> = self
            .selections
            .iter()
            .filter_map(|s| s.package.id)
            .collect();
        let mut manifests = None;
        let listed = std::cell::LazyCell::new(|| {
            content::list_formats::package_tasks(&self.text)
                .into_iter()
                .filter_map(|task| Uuid::parse_str(&task.id).ok())
                .collect::<BTreeSet<_>>()
        });
        for selection in &mut self.selections {
            if selection.package.id.is_none()
                && selection.package.key.is_none()
                && let Some(raw) = selection.package.link.as_deref()
            {
                let manifests = manifests.get_or_insert_with(|| {
                    let manifests = std::iter::once(builtin_manifest())
                        .chain(modules.iter().filter_map(|module| {
                            content::read_folder(&module.path)
                                .ok()?
                                .entries
                                .iter()
                                .find(|entry| entry.kind == "package")
                                .cloned()
                        }))
                        .collect::<Vec<_>>();
                    content::formats::Readable::new(&manifests)
                });
                if let Ok(id) = manifests.resolve(raw, |_| true) {
                    if explicit.contains(&id) {
                        self.companions.insert(raw.to_owned(), id);
                        continue;
                    }
                    if listed.contains(&id) {
                        self.keep_by_name.insert(id, raw.to_owned());
                    }
                    selection.package = EntryRef::id(id);
                }
            }
        }
        self.unresolved = self
            .selections
            .extract_if(.., |s| s.package.id.is_none() && s.package.key.is_none())
            .collect();
    }

    /// The file's words with `selections` as its package choices, as `save` writes them. Nothing
    /// is written.
    pub fn text_with(&self, selections: &[PackageSelection]) -> Result<String, String> {
        self.package_edit(selections).map(|(text, _)| text)
    }

    fn package_edit(
        &self,
        selections: &[PackageSelection],
    ) -> Result<(String, Vec<usize>), String> {
        let mut preserved = Vec::new();
        for named in &self.unresolved {
            if let Some(&id) = named
                .package
                .link
                .as_ref()
                .and_then(|link| self.companions.get(link))
            {
                let Some(choice) = selections.iter().find(|s| s.package.id == Some(id)) else {
                    continue;
                };
                if selections_in(&self.path, &self.text)?
                    .iter()
                    .any(|old| old.package.id == Some(id) && old.selection != choice.selection)
                {
                    return Err(self.companion_error(id, named));
                }
            }
            preserved.push(named);
        }
        // Match the original named tasks before a newly chosen namesake can claim one.
        let choices = preserved.iter().copied().chain(selections);
        // Callers without a catalogue still have their named tasks in selections.
        let names = choices
            .clone()
            .filter_map(|s| s.package.link.as_deref())
            .collect();
        let packages = choices
            .map(|choice| {
                let Some(name) = choice.package.id.and_then(|id| self.keep_by_name.get(&id)) else {
                    return serde_yaml_ng::to_value(choice);
                };
                let mut named = choice.clone();
                named.name = Some(name.clone());
                named.package.id = None;
                named.package.link = Some(name.clone());
                serde_yaml_ng::to_value(named)
            })
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        let (text, order) = content::list_formats::patch_packages(&self.text, packages)?;
        let mut entries = content::read_directory(&self.campaign.path)?.0;
        entries.extend(content::builtin::entries().iter().cloned());
        let text = content::list_formats::write_resolved_except(
            &text,
            &content::formats::Readable::new(&entries),
            &names,
        )?;
        let order = order
            .into_iter()
            .filter_map(|i| i.checked_sub(preserved.len()))
            .collect();
        Ok((text, order))
    }

    fn companion_error(&self, id: Uuid, named: &PackageSelection) -> String {
        let name = named.display_name();
        let lines = content::list_formats::package_tasks(&self.text)
            .into_iter()
            .filter(|task| {
                (task.id.is_empty() && task.name == name) || Uuid::parse_str(&task.id) == Ok(id)
            })
            .map(|task| (self.text[..task.lines[0].start].lines().count() + 1).to_string())
            .collect::<Vec<_>>();
        format!(
            "Check {name} on lines {} of {}. Keep one checked task before changing its entries.",
            lines.join(" and "),
            self.path
        )
    }

    /// The one write of the package choices (Save selections and Remove). A write that drops a
    /// choice the file holds waits while a file of the campaign may require anything
    /// (`Folder::may_require_anything`: of unknown content, or with requirements Splat cannot
    /// read): that file may need what is dropped. It asks the files now, whatever the page last
    /// read. A write that only adds goes through.
    pub fn save(&mut self) -> Result<(), String> {
        self.save_wrote().map(|_| ())
    }

    /// `save`, with what the guarded writer did: the exact bytes it replaced and wrote.
    pub fn save_wrote(&mut self) -> Result<Wrote, String> {
        let narrows = selections_in(&self.path, &self.text).map_or(true, |mut old| {
            old.retain(|s| !self.unresolved.contains(s));
            narrows(&old, &self.selections)
        });
        // The files as they are now: an outside edit since the page loaded counts.
        if narrows
            && let Some(path) = content::read_folder(&self.campaign.path)?.may_require_anything()
        {
            return Err(save_lock_words(path));
        }
        let (text, order) = self.package_edit(&self.selections)?;
        #[allow(
            clippy::disallowed_methods,
            reason = "write the campaign manifest after checking package choices"
        )]
        let (_, wrote) = save_entry(
            &self.campaign.path,
            &self.path,
            self.baseline.as_deref(),
            &text,
        )?;
        note_path(&self.campaign.path, &self.path)?;
        self.baseline = Some(text.clone());
        self.text = text;
        self.unresolved.retain(|named| {
            named
                .package
                .link
                .as_ref()
                .and_then(|link| self.companions.get(link))
                .is_none_or(|id| self.selections.iter().any(|s| s.package.id == Some(*id)))
        });
        self.companions
            .retain(|_, id| self.selections.iter().any(|s| s.package.id == Some(*id)));
        self.selections = order
            .into_iter()
            .map(|i| self.selections[i].clone())
            .collect();
        Ok(wrote)
    }
}

/// Why the package choices cannot drop anything now: a file of unknown content.
pub fn save_lock_words(path: &str) -> String {
    format!("Fix {path} first.")
}

/// The package choices a campaign manifest's text holds.
fn selections_in(path: &str, text: &str) -> Result<Vec<PackageSelection>, String> {
    selections_of(&Entry::parse(path, text)?)
}

fn selections_of(entry: &Entry) -> Result<Vec<PackageSelection>, String> {
    match entry.fields.get("splat_packages") {
        Some(value) => serde_yaml_ng::from_value(value.clone())
            .map_err(|e| format!("Invalid package selection: {e}")),
        None => Ok(Vec::new()),
    }
}

/// Whether `new` leaves out a package or an entry that `old` chooses.
fn narrows(old: &[PackageSelection], new: &[PackageSelection]) -> bool {
    old.iter().any(
        |old| match new.iter().find(|new| new.package == old.package) {
            None => true,
            Some(new) => match (&old.selection, &new.selection) {
                (_, Selection::All) => false,
                (Selection::All, Selection::Selected { .. }) => true,
                (Selection::Selected { entries: had }, Selection::Selected { entries: has }) => {
                    fn key(entry: &EntryRef) -> (Option<Uuid>, Option<&str>, Option<&str>) {
                        #[cfg(test)]
                        reference_work::MEMBERSHIP.set(reference_work::MEMBERSHIP.get() + 1);
                        let link = if entry.id.is_none() && entry.key.is_none() {
                            entry.link.as_deref()
                        } else {
                            None
                        };
                        (entry.id, entry.key.as_deref(), link)
                    }
                    let kept: HashSet<_> = has.iter().map(key).collect();
                    had.iter().any(|entry| !kept.contains(&key(entry)))
                }
            },
        },
    )
}

/// Recheck destination ownership before a reviewed copy is written.
pub fn check_destination(root: &Path, id: Uuid, private: bool) -> Result<(), String> {
    let folder = content::read_folder(root)?;
    let (kind, file) = if private {
        ("campaign", "Campaign.md")
    } else {
        ("package", "Package.md")
    };
    // A broken neighbour cannot prevent creating a new file. A broken owner
    // or a second claim to the owner's identity cannot authorize that write.
    let owner = |entry: &Entry| {
        entry.id == id
            || (matches!(entry.kind.as_str(), "campaign" | "package")
                && !campaign_package::is_manifest(entry))
    };
    for error in &folder.errors {
        if error.path == file
            || (!private && error.path == "Module.md")
            || folder.known(&error.path).is_some_and(owner)
            || folder.text(&error.path).and_then(note_id) == Some(id)
        {
            return Err(format!("{}: {}", error.path, error.message));
        }
    }
    let mut claims = folder.entries.iter().filter(|entry| owner(entry));
    let Some(manifest) = claims.next() else {
        return Err(format!(
            "Cannot find {file}. Check the destination folder and try again."
        ));
    };
    if manifest.id != id || manifest.kind != kind || claims.next().is_some() {
        return Err(format!(
            "Check {}. The destination owner changed. Reload its registration before copying.",
            manifest.path
        ));
    }
    Ok(())
}

/// A fresh copy of the note `source_text` (whose entry is `entry`) named `name`, and its new id:
/// the ONE list of what a copy does not keep. It gets a new id and no key (a key names one
/// entry), its own name, its source as its origin, its first heading renamed, its references to
/// its own id or key pointed at itself, and `\n` line endings; an encounter's `Keep in Ready when
/// played` is not copied. Copy to campaign and an encounter's Duplicate both make a copy through
/// it.
pub fn fresh_copy(source_text: &str, entry: &Entry, name: &str) -> Result<(Uuid, String), String> {
    let new_id = crate::hermetic::new_uuid();
    let normalized = source_text.replace("\r\n", "\n");
    // A were-creature's curse makes more of this creature, and the copy's makes more of the
    // copy. Prose that only names the original keeps its words.
    let normalized = if let Some((generated, tail)) =
        normalized.rsplit_once("\n<!-- splat-generated-sha256:")
        && let Some((_, notes)) = tail.split_once(" -->\n")
    {
        format!("{generated}{notes}")
    } else {
        normalized
    };
    let source_text = if entry.kind == "world" {
        // A World note can name itself in a flat field or a named relationship.
        redirect_reference(&normalized, entry, new_id)?
    } else {
        own_references_to(&normalized, entry, new_id)
    };
    let mut text = patch_fields(
        &source_text,
        &[
            ("splat_id", Some(new_id.to_string().into())),
            ("splat_key", None),
            ("splat_name", Some(name.into())),
            ("splat_origin", Some(entry.id.to_string().into())),
        ],
    )?;
    // An encounter's own setting: the copy starts as any new encounter does. The setup is
    // written where the note keeps it (`patch_model`: its table and its data block).
    if let Some(mut setup) = Entry::parse(&entry.path, &text)?
        .fields
        .get("splat_encounter")
        .cloned()
        && setup
            .as_mapping_mut()
            .and_then(|setup| setup.remove("repeatable"))
            .is_some()
    {
        text = content::formats::patch_model(&text, &[("splat_encounter", Some(setup))])?;
    }
    // Rename only the first matching H1. Keep all other prose and citations.
    let body_start = text.find("\n---").map(|at| at + "\n---".len()).unwrap_or(0);
    let mut offset = body_start;
    for line in text[body_start..].split_inclusive('\n') {
        if let Some(heading) = line.trim_end().strip_prefix("# ") {
            if heading.trim() == entry.name {
                let end = offset + line.trim_end().len();
                text.replace_range(offset..end, &format!("# {name}"));
            }
            break;
        }
        offset += line.len();
    }
    Ok((new_id, text))
}

/// A note's text, with each line that refers to the note itself now referring to another id.
fn own_references_to(text: &str, entry: &Entry, new_id: Uuid) -> String {
    let own_id = entry.id.to_string();
    let quoted = |value: &str| {
        [
            value.to_owned(),
            format!("\"{value}\""),
            format!("'{value}'"),
        ]
    };
    text.split_inclusive('\n')
        .map(|line| {
            let trimmed = line.trim_end();
            let body = trimmed.trim_start();
            let (marker, field) = body
                .strip_prefix("- ")
                .map_or(("", body), |rest| ("- ", rest));
            let own = field.strip_prefix("key: ").is_some_and(|value| {
                entry
                    .key
                    .as_ref()
                    .is_some_and(|key| quoted(key).iter().any(|form| form == value))
            }) || field
                .strip_prefix("id: ")
                .is_some_and(|value| quoted(&own_id).iter().any(|form| form == value));
            if !own {
                return line.to_owned();
            }
            let indent = &trimmed[..trimmed.len() - body.len()];
            format!("{indent}{marker}id: {new_id}{}", &line[trimmed.len()..])
        })
        .collect()
}

/// Reconnect structured references without changing the note's prose or other fields.
pub fn redirect_reference(text: &str, old: &Entry, new_id: Uuid) -> Result<String, String> {
    Redirects::new([(old, new_id)]).apply(text)
}

/// A folder has one redirect per source, in the order the DM chose.
/// Index them once, then visit each file's fields and links once.
#[derive(Default)]
struct Redirects {
    readable: content::formats::Readable,
    ids: BTreeMap<String, usize>,
    keys: BTreeMap<String, usize>,
    names: BTreeMap<String, usize>,
    paths: BTreeMap<String, usize>,
    replacements: Vec<Uuid>,
}

impl Redirects {
    fn new<'a>(pairs: impl IntoIterator<Item = (&'a Entry, Uuid)>) -> Self {
        let mut index = Self::default();
        let mut entries = Vec::new();
        for (old, new_id) in pairs {
            let at = entries.len();
            entries.push(old);
            index.replacements.push(new_id);
            index.ids.entry(old.id.to_string()).or_insert(at);
            if let Some(key) = &old.key {
                index.keys.entry(key.clone()).or_insert(at);
            }
            index
                .names
                .entry(old.name.to_ascii_lowercase())
                .or_insert(at);
            index
                .paths
                .entry(old.path.trim_end_matches(".md").to_owned())
                .or_insert(at);
        }
        index.readable = content::formats::Readable::new(entries);
        index
    }

    fn link(&self, name: &str) -> Option<Uuid> {
        [
            self.names.get(&name.to_ascii_lowercase()),
            self.ids.get(name),
            self.keys.get(name),
            self.paths.get(name.trim_end_matches(".md")),
        ]
        .into_iter()
        .flatten()
        .min()
        .map(|&at| self.replacements[at])
    }

    fn replace(&self, value: &mut Value) {
        match value {
            Value::Mapping(map) => {
                let id = map
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|raw| self.ids.get(raw));
                let key = map
                    .get("key")
                    .and_then(Value::as_str)
                    .and_then(|raw| self.keys.get(raw));
                if let Some(&at) = id.into_iter().chain(key).min() {
                    let new_id = self.replacements[at];
                    map.remove("key");
                    map.remove("link");
                    map.insert("id".into(), new_id.to_string().into());
                }
                if let Some(Value::Mapping(related)) = map.get_mut("related") {
                    // Preserve the order of untouched labels, then append redirected
                    // labels in source order (id before key for the same entry).
                    let mut moves: Vec<_> = related
                        .keys()
                        .filter_map(|target| {
                            let raw = target.as_str()?;
                            let id = self.ids.get(raw).map(|&at| (at, false));
                            let key = self.keys.get(raw).map(|&at| (at, true));
                            Some((id.into_iter().chain(key).min()?, target.clone()))
                        })
                        .collect();
                    moves.sort_unstable_by_key(|(order, _)| *order);
                    for ((at, _), target) in moves {
                        if let Some(label) = related.remove(target) {
                            related.insert(self.replacements[at].to_string().into(), label);
                        }
                    }
                }
                for value in map.values_mut() {
                    self.replace(value);
                }
            }
            Value::Sequence(values) => {
                for value in values {
                    self.replace(value);
                }
            }
            _ => {}
        }
    }

    fn replacement(&self, raw: &str) -> Option<Uuid> {
        self.readable
            .first_copy_target(raw)
            .map(|at| self.replacements[at])
    }

    fn redirect_single(&self, value: &mut Value) {
        if let Some(id) = value.as_str().and_then(|raw| self.replacement(raw)) {
            *value = serde_yaml_ng::to_value(EntryRef::id(id)).expect("entry reference");
        }
    }

    fn redirect_world(&self, world: &mut Value) {
        for field in content::formats::WORLD_REFERENCES {
            if let Some(value) = world.get_mut(field) {
                self.redirect_single(value);
            }
        }
        // Lists store strings, not the reference mappings used by single links.
        for &field in content::formats::WORLD_LISTS {
            if let Some(values) = world.get_mut(field).and_then(Value::as_sequence_mut) {
                for value in values {
                    if let Some(id) = value.as_str().and_then(|raw| self.replacement(raw)) {
                        *value = id.to_string().into();
                    }
                }
            }
        }
        if let Some(values) = world
            .get_mut("relationships")
            .and_then(Value::as_sequence_mut)
        {
            for value in values {
                if let Some(words) = value.as_str()
                    && let Some((_, link)) = crate::world::named_relationship(words)
                    && let Some(id) = self.replacement(link)
                {
                    let replacement = crate::world::redirect_links(link, |_| Some(id));
                    *value = words.replacen(link, &replacement, 1).into();
                }
            }
        }
    }

    fn apply(&self, text: &str) -> Result<String, String> {
        let entry = Entry::parse("reference.md", text)?;
        let mut changes = Vec::new();
        for (key, value) in entry.fields.iter() {
            if ["splat_id", "splat_origin"].contains(&key.as_str().unwrap_or_default()) {
                continue;
            }
            let mut updated = value.clone();
            // Readable references are model leaves, never prose substitutions.
            if key.as_str() == Some("splat_requires") {
                if let Some(values) = updated.as_sequence_mut() {
                    for value in values {
                        self.redirect_single(value);
                    }
                }
            } else if key.as_str() == Some("splat_world") {
                self.redirect_world(&mut updated);
            }
            self.replace(&mut updated);
            if updated != *value {
                changes.push((key.as_str().ok_or("Invalid field name")?, Some(updated)));
            }
        }
        let updated = content::formats::patch_model(text, &changes)?;
        let Some((front, body)) = crate::session_notes::split_note(&updated) else {
            return Ok(updated);
        };
        Ok(format!(
            "{front}{}",
            crate::world::redirect_links(body, |name| self.link(name))
        ))
    }
}

#[derive(Clone)]
pub struct CopySource {
    pub entry: Entry,
    pub text: String,
    pub root: Option<PathBuf>,
    pub campaign: Option<Campaign>,
}
#[derive(Serialize, Deserialize)]
pub struct CopyPlan {
    pub root: PathBuf,
    pub relative: String,
    pub text: String,
    source_path: Option<PathBuf>,
    source_text: String,
    dependency_files: Vec<(PathBuf, Arc<str>)>,
    pub dependencies: Vec<String>,
    pub shared: Vec<SharedCopy>,
}

/// A file in the reviewed batch. Only the whole plan can validate and save it.
#[derive(Serialize, Deserialize)]
pub struct SharedCopy {
    pub relative: String,
    pub text: String,
}

#[derive(Clone, Copy)]
enum CopyMode {
    /// A caller that can only show and save one note.
    Single(Option<Uuid>),
    /// The dialog can offer a review of all required copies.
    Review(Option<Uuid>),
}

type SavedCopy = (Entry, FileAct<Option<String>, String>);

impl CopyPlan {
    fn requirements(entry: &Entry, catalogue: &Catalogue) -> Result<Vec<Reference>, String> {
        let mut entry = entry.clone();
        if let Some(values) = entry
            .fields
            .get_mut("splat_requires")
            .and_then(Value::as_sequence_mut)
        {
            for value in values {
                if let Some(raw) = value.as_str() {
                    let id = catalogue.links.resolve(raw, |_| true)?;
                    *value =
                        serde_yaml_ng::to_value(EntryRef::id(id)).map_err(|e| e.to_string())?;
                }
            }
        }
        content::required_references(&entry).or_stop()
    }

    pub fn prepare(
        source: &CopySource,
        destination: &Path,
        destination_campaign: Option<Uuid>,
        name: &str,
        folder: &str,
        catalogue: &Catalogue,
    ) -> Result<Self, String> {
        Self::prepare_inner(
            source,
            destination,
            CopyMode::Single(destination_campaign),
            name,
            folder,
            catalogue,
        )
    }

    pub fn review(
        source: &CopySource,
        destination: &Path,
        destination_campaign: Option<Uuid>,
        name: &str,
        folder: &str,
        catalogue: &Catalogue,
    ) -> Result<Self, String> {
        Self::prepare_inner(
            source,
            destination,
            CopyMode::Review(destination_campaign),
            name,
            folder,
            catalogue,
        )
    }

    fn prepare_inner(
        source: &CopySource,
        destination: &Path,
        mode: CopyMode,
        name: &str,
        folder: &str,
        catalogue: &Catalogue,
    ) -> Result<Self, String> {
        Self::check_name(&source.entry, name)?;
        let mut dependencies = BTreeSet::new();
        let mut queue = VecDeque::from([&source.entry]);
        let mut seen = BTreeSet::from([source.entry.id]);
        let mut required_by = BTreeMap::<Uuid, Vec<Uuid>>::new();
        let mut sharing = false;
        while let Some(entry) = queue.pop_front() {
            for reference in Self::requirements(entry, catalogue)? {
                let id = catalogue.resolve(&reference)?;
                // Keep every edge, even one that closes a cycle or joins two branches.
                if matches!(mode, CopyMode::Review(_)) {
                    required_by.entry(id).or_default().push(entry.id);
                }
                if !seen.insert(id) {
                    continue;
                }
                let dependency = &catalogue.entries[&id];
                if dependency.private {
                    match mode {
                        CopyMode::Single(owner) | CopyMode::Review(owner)
                            if owner == Some(dependency.owner) => {}
                        CopyMode::Single(_) => {
                            return Err(format!(
                                "{} needs {}, which is in this campaign only.",
                                source.entry.name, dependency.entry.name
                            ));
                        }
                        CopyMode::Review(_) => sharing = true,
                    }
                }
                dependencies.insert(dependency.entry.name.clone());
                queue.push_back(&dependency.entry);
            }
        }
        let (id, file) = Self::copy_file(&source.entry, &source.text, destination, name, folder)?;
        let mut plan = Self {
            root: destination.into(),
            shared: Vec::new(),
            relative: file.relative,
            text: file.text,
            dependency_files: seen
                .iter()
                .filter_map(|id| catalogue.files.get(id).cloned())
                .collect(),
            dependencies: dependencies.into_iter().collect(),
            source_path: source
                .root
                .as_ref()
                .map(|r| note_path(r, &source.entry.path))
                .transpose()?,
            source_text: source.text.clone(),
        };
        if sharing {
            // Copy the private entries and every intermediate that needs one.
            let mut copying: BTreeSet<_> = seen
                .into_iter()
                .filter(|id| catalogue.entries.get(id).is_some_and(|e| e.private))
                .collect();
            let mut pending = VecDeque::from_iter(copying.iter().copied());
            while let Some(id) = pending.pop_front() {
                for &parent in required_by.get(&id).into_iter().flatten() {
                    if copying.insert(parent) {
                        pending.push_back(parent);
                    }
                }
            }
            copying.remove(&source.entry.id);
            plan.prepare_sharing(&source.entry, id, folder, catalogue, copying)?;
        }
        Ok(plan)
    }

    /// Assign all new identities before redirecting links, including cycles.
    fn prepare_sharing(
        &mut self,
        source: &Entry,
        new_id: Uuid,
        folder: &str,
        catalogue: &Catalogue,
        copying: BTreeSet<Uuid>,
    ) -> Result<(), String> {
        let mut mapping = vec![(source, new_id)];
        for id in copying {
            let entry = &catalogue.entries[&id].entry;
            let (path, text) = catalogue
                .files
                .get(&id)
                .ok_or("The required note has no readable file. Reload and try again.")?;
            if !path
                .ancestors()
                .any(|root| note_path(root, &entry.path).is_ok_and(|candidate| candidate == *path))
            {
                return Err("Required note folder is missing".into());
            }
            Self::check_name(entry, &entry.name)?;
            let (id, file) = Self::copy_file(entry, text, &self.root, &entry.name, folder)?;
            mapping.push((entry, id));
            self.shared.push(file);
        }
        let redirects = Redirects::new(mapping);
        self.text = redirects.apply(&self.text)?;
        for dependency in &mut self.shared {
            dependency.text = redirects.apply(&dependency.text)?;
        }
        let mut paths = BTreeSet::from([&self.relative]);
        for file in &self.shared {
            if !paths.insert(&file.relative) {
                return Err(
                    "Two copies need the same file name. Rename a source note before sharing."
                        .into(),
                );
            }
        }
        Ok(())
    }

    fn check_name(entry: &Entry, name: &str) -> Result<(), String> {
        if ["package", "campaign", "reference"].contains(&entry.kind.as_str()) {
            return Err("Copy a content entry, not an owner manifest or source archive.".into());
        }
        if name.trim().is_empty()
            || name.contains(['/', '\\', '\n', '\r'])
            || [".", ".."].contains(&name)
        {
            return Err("Enter a note name without path separators or line breaks.".into());
        }
        Ok(())
    }

    fn copy_file(
        entry: &Entry,
        source_text: &str,
        destination: &Path,
        name: &str,
        folder: &str,
    ) -> Result<(Uuid, SharedCopy), String> {
        let (id, mut text) = fresh_copy(source_text, entry, name.trim())?;
        // Preserve the full original body and source citations; append attribution for bundled material.
        if entry
            .key
            .as_ref()
            .is_some_and(|k| k.starts_with("dnd2024:"))
            && !text.contains(content::builtin::ATTRIBUTION)
        {
            text.push_str("\n\n");
            text.push_str(content::builtin::ATTRIBUTION);
            text.push('\n');
        }
        let relative = if folder.trim().is_empty() || folder == "." {
            format!("{}.md", name.trim())
        } else {
            format!("{}/{}.md", folder.trim().trim_end_matches('/'), name.trim())
        };
        let path = note_path(destination, &relative)?;
        if path.exists() {
            return Err(
                "A note already exists at this destination. Choose another name or folder.".into(),
            );
        }
        Entry::parse(&relative, &text)?;
        Ok((id, SharedCopy { relative, text }))
    }

    fn validate(&self) -> Result<(), String> {
        for relative in
            std::iter::once(&self.relative).chain(self.shared.iter().map(|f| &f.relative))
        {
            if note_path(&self.root, relative)?.exists() {
                return Err(
                    "A note already exists at this destination. Review the copies again.".into(),
                );
            }
        }
        for (path, original) in &self.dependency_files {
            if fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?
                != original.as_ref()
            {
                return Err("A required entry changed after review. Close the dialog and review a new copy.".into());
            }
        }
        if let Some(path) = &self.source_path
            && fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?
                != self.source_text
        {
            return Err("The source changed on disk. Reload it and review a new copy.".into());
        }
        Ok(())
    }
    pub fn save(&self) -> Result<Entry, String> {
        self.save_act().map(|(entry, _)| entry)
    }

    pub fn save_act(&self) -> Result<SavedCopy, String> {
        self.save_together(None)
    }

    /// Copy all dependencies and redirect the referring note in the same guarded batch.
    pub fn save_linked(&self, source: &Entry, path: &str, before: &str) -> Result<Made, String> {
        let copy = Entry::parse(&self.relative, &self.text)?;
        let after = redirect_reference(before, source, copy.id)?;
        self.save_together(Some((path, before, &after)))
            .map(|(_, act)| Made {
                act,
                root: self.root.clone(),
                scope: EntryScope::Library,
            })
    }

    fn save_together(&self, link: Option<(&str, &str, &str)>) -> Result<SavedCopy, String> {
        self.validate()?;
        let mut changes = Vec::new();
        let entry = self.prepare_files(&mut changes)?;
        if let Some((path, before, after)) = link {
            Entry::parse(path, after)?;
            let file = note_path(&self.root, path)?;
            writable(Some(&self.root), &file).map_err(|e| e.note_words(path))?;
            changes.push(Change {
                path: file,
                before: Some(before.to_owned()),
                after: after.to_owned(),
            });
        }
        let act = FileAct::write_with(changes, |_| FileAction::CopyInto(&self.root))?;
        Ok((entry, act))
    }

    fn prepare_files(
        &self,
        changes: &mut Vec<Change<Option<String>, String>>,
    ) -> Result<Entry, String> {
        let mut add = |relative: &str, text: &str| -> Result<Entry, String> {
            let path = note_path(&self.root, relative)?;
            let folder = path.parent().ok_or("Missing destination folder")?;
            fs::create_dir_all(folder)
                .map_err(splat_content::file_fault::on_make_folder(folder))?;
            let entry = Entry::parse(relative, text)?;
            writable(Some(&self.root), &path).map_err(|e| e.note_words(relative))?;
            changes.push(Change {
                path,
                before: None,
                after: text.to_owned(),
            });
            Ok(entry)
        };
        for dependency in &self.shared {
            add(&dependency.relative, &dependency.text)?;
        }
        add(&self.relative, &self.text)
    }
}

#[cfg(feature = "test-support")]
#[path = "content_workspace/workflow_tests.rs"]
mod workflow_tests;
#[cfg(feature = "test-support")]
pub use workflow_tests::package_copy_keeps_original_entries_encounters_and_byte_exact_undo;

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use splat::content::formats::patch_model as patch_fields;

    #[test]
    fn changed_package_id_keeps_entries_and_repairs_the_actual_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let manifest = note_text("Marches", "package", Some("marches"));
        fs::write(temp.path().join("Module.md"), &manifest).unwrap();
        let module = crate::library::local_module(temp.path()).unwrap();
        let wolf = note_text("Wolf", "creature", None);
        let wolf_id = note_id(&wolf).unwrap();
        fs::write(temp.path().join("Wolf.md"), &wolf).unwrap();
        let changed = patch_fields(
            &manifest,
            &[("splat_id", Some(Uuid::new_v4().to_string().into()))],
        )
        .unwrap();
        fs::write(temp.path().join("Module.md"), &changed).unwrap();
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
        assert!(catalogue.entries.contains_key(&wolf_id));
        assert!(catalogue.manifest_problems[&module.id].contains("another identity"));
        // M0043: a note changed on disk is a new reading of its folder, so the catalogue is
        // built again and never handed back from the last build of the same folders.
        let renamed = patch_fields(&wolf, &[("splat_name", Some("Dire Wolf".into()))]).unwrap();
        fs::write(temp.path().join("Wolf.md"), &renamed).unwrap();
        let again = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
        assert_eq!(again.entries[&wolf_id].entry.name, "Dire Wolf");
        fs::write(temp.path().join("Wolf.md"), &wolf).unwrap();
        let repair = ManifestWrite::write(&module).unwrap();
        assert_eq!(
            crate::library::local_module(temp.path()).unwrap().id,
            module.id
        );
        assert!(!temp.path().join("Package.md").exists());
        repair.undo().unwrap();
        assert_eq!(
            fs::read_to_string(temp.path().join("Module.md")).unwrap(),
            changed
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("Wolf.md")).unwrap(),
            wolf
        );
    }

    #[test]
    fn folder_identity_repair_redirects_its_links_and_undo_checks_every_file() {
        let temp = tempfile::tempdir().unwrap();
        let wolf = note_text("Wolf", "creature", None);
        let old = Entry::parse("Wolf.md", &wolf).unwrap();
        let rule = patch_fields(
            &note_text("Rule", "rule", None),
            &[(
                "splat_requires",
                Some(serde_yaml_ng::to_value(vec![EntryRef::id(old.id)]).unwrap()),
            )],
        )
        .unwrap();
        fs::write(temp.path().join("Wolf.md"), &wolf).unwrap();
        let second = temp.path().join("Rule.md");
        fs::write(&second, &rule).unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Test", temp.path());
        let shown = crate::library::Loaded::fixture(
            [("Wolf.md", &wolf), ("Rule.md", &rule)]
                .into_iter()
                .map(|(path, text)| {
                    crate::library::Note::from_entry(
                        Entry::parse(path, text).unwrap(),
                        text.clone(),
                        crate::library::Owner::Campaign(campaign.clone()),
                    )
                })
                .collect(),
        );
        let copies = [0, 1].map(|at| shown.duplicate_entry(at).unwrap());
        let mut other = campaign.clone();
        other.id = Uuid::new_v4();
        let foreign = crate::library::Loaded::fixture(vec![crate::library::Note::from_entry(
            Entry::parse("Rule.md", &rule).unwrap(),
            rule.clone(),
            crate::library::Owner::Campaign(other),
        )]);
        let mixed = [copies[0].clone(), foreign.duplicate_entry(0).unwrap()];
        assert!(
            ContentEdits::new_identities(&mixed).is_err_and(|why| why.contains("Rule.md"))
                && fs::read_to_string(temp.path().join("Wolf.md")).unwrap() == wolf
                && fs::read_to_string(&second).unwrap() == rule,
            "A folder repair cannot combine two registrations at one path"
        );
        let repair = || ContentEdits::new_identities(&copies);
        for other in [
            note_text("Other", "rule", None),
            patch_fields(&rule, &[("splat_key", Some("test:corrected".into()))]).unwrap(),
        ] {
            fs::write(&second, &other).unwrap();
            assert!(
                repair().is_err_and(|why| why.contains("Rule.md"))
                    && fs::read_to_string(temp.path().join("Wolf.md")).unwrap() == wolf
                    && fs::read_to_string(&second).unwrap() == other,
                "duplicate-folder-replaced: check the second file before writing the first"
            );
        }
        fs::write(&second, &rule).unwrap();
        let (edits, _) = repair().unwrap();
        let (entries, errors) = content::read_directory(temp.path()).unwrap();
        assert!(errors.is_empty());
        let new = entries.iter().find(|entry| entry.name == "Wolf").unwrap();
        let rule_entry = entries.iter().find(|entry| entry.name == "Rule").unwrap();
        assert_ne!(new.id, old.id);
        assert_eq!(
            content::required_references(rule_entry).or_stop().unwrap(),
            vec![Reference::Id(new.id)]
        );
        let repaired_wolf = fs::read_to_string(temp.path().join("Wolf.md")).unwrap();
        fs::write(temp.path().join("Rule.md"), "Later edit").unwrap();
        assert!(
            edits.undo().unwrap_err().contains("Rule.md"),
            "Name the second file in the original batch"
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("Wolf.md")).unwrap(),
            repaired_wolf
        );
        fs::write(temp.path().join("Rule.md"), &edits.act.files()[1].after).unwrap();
        edits.undo().unwrap();
        assert_eq!(
            fs::read_to_string(temp.path().join("Wolf.md")).unwrap(),
            wolf
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("Rule.md")).unwrap(),
            rule
        );
    }

    #[test]
    fn identity_repair_keeps_a_different_heading_and_other_fields() {
        let before =
            note_text("Rook", "creature", None).replace("# Rook", "# Watch captain") + "\n# Rook\n";
        let id = Uuid::new_v4();
        let after = new_note_identity(&before, "Rook copy.md", id).unwrap();
        let parsed = Entry::parse("Rook copy.md", &after).unwrap();
        assert_eq!(parsed.id, id);
        assert_eq!(parsed.name, "Rook copy");
        assert_eq!(
            parsed.fields["splat_creature"],
            Entry::parse("Rook.md", &before).unwrap().fields["splat_creature"]
        );
        assert!(parsed.body.contains("# Watch captain\n"));
        assert!(parsed.body.contains("# Rook\n"));
    }

    #[test]
    fn duplicate_keys_keep_both_files_and_other_content_available() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("Package.md"),
            note_text("Test", "package", Some("test")),
        )
        .unwrap();
        let module = crate::library::local_module(temp.path()).unwrap();
        let mut ids = Vec::new();
        for name in ["First", "Second", "Third"] {
            let text = patch_fields(
                &note_text(name, "creature", None),
                &[("splat_key", Some("test:wolf".into()))],
            )
            .unwrap();
            ids.push(Entry::parse(name, &text).unwrap().id);
            fs::write(temp.path().join(format!("{name}.md")), text).unwrap();
        }
        let catalogue = Catalogue::load(&[module], None).unwrap();
        assert!(ids.iter().all(|id| catalogue.entries.contains_key(id)));
        assert!(
            catalogue
                .resolve(&Reference::Key("test:wolf".into()))
                .is_err()
        );
        let errors = catalogue.errors.join("\n");
        assert!(
            errors.contains("First.md")
                && errors.contains("Second.md")
                && errors.contains("Third.md")
        );
    }

    #[test]
    fn package_copy_refuses_broken_files_without_changing_the_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let manifest = note_text("Original", "package", Some("original"));
        fs::write(temp.path().join("Package.md"), &manifest).unwrap();
        let folder = temp.path().join("Rules");
        fs::create_dir(&folder).unwrap();
        let path = folder.join("Broken.md");
        fs::write(&path, "---\nsplat_id: [\n---\n").unwrap();
        assert!(PackageCopy::write(temp.path(), "Copy").is_err());
        let broken = fs::read_to_string(&path).unwrap();
        let fixed = note_text("Fixed", "rule", None);
        let repair = ContentEdits::write(vec![(
            temp.path().into(),
            "Rules/Broken.md".into(),
            broken.clone(),
            fixed,
        )])
        .unwrap();
        crate::file_batch::fail_read(Some(&path));
        let retry = repair.on_disk()
            && repair
                .undo()
                .is_err_and(|why| why.contains("no permission to read Rules/Broken.md"));
        crate::file_batch::fail_read(None);
        assert!(
            retry,
            "a read fault allows a retry and names the unreadable file"
        );
        let read = content::read_folder(temp.path()).unwrap();
        let other = note_text("Other", "rule", None);
        fs::write(&path, &other).unwrap();
        assert!(
            PackageCopy::copy_folder(temp.path().into(), &read, "Copy", "package")
                .is_err_and(|why| why.contains("Rules/Broken.md"))
                && fs::read_to_string(&path).unwrap() == other
                && fs::read_to_string(temp.path().join("Package.md")).unwrap() == manifest,
            "copy-source-changed: do not assign a new ID to an unseen replacement"
        );
        fs::write(&path, read.text("Rules/Broken.md").unwrap()).unwrap();
        let writable = fs::metadata(&path).unwrap().permissions();
        let mut locked = writable.clone();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked).unwrap();
        let permissions = fs::metadata(&folder).unwrap().permissions();
        let mut locked = permissions.clone();
        locked.set_readonly(true);
        fs::set_permissions(&folder, locked).unwrap();
        let copy = PackageCopy::write(temp.path(), "Copy");
        fs::set_permissions(&folder, permissions).unwrap();
        fs::set_permissions(&path, writable).unwrap();
        assert!(
            copy.err()
                .is_some_and(|why| why.contains("Rules/Broken.md")),
            "Name the package member whose folder refused the write"
        );
        repair.undo().unwrap();
        assert!(
            repair.inverse_files().is_err(),
            "a combined Undo cannot reuse a spent repair"
        );
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            broken,
            "Undo restores the broken text without parsing it"
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("Package.md")).unwrap(),
            manifest
        );
    }

    #[test]
    fn manifest_write_preserves_identity_entries_and_supports_safe_undo() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("package");
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("Module.md"),
            note_text("Test", "package", Some("test")),
        )
        .unwrap();
        let module = crate::library::local_module(&folder).unwrap();
        let wolf = patch_fields(
            &note_text("Wolf", "creature", None),
            &[("splat_key", Some("test:wolf".into()))],
        )
        .unwrap();
        fs::write(module.path.join("Wolf.md"), wolf).unwrap();
        let valid = fs::read_to_string(module.path.join("Module.md")).unwrap();
        fs::rename(
            module.path.join("Module.md"),
            module.path.join("Package.md"),
        )
        .unwrap();
        let count = Catalogue::load(std::slice::from_ref(&module), None)
            .unwrap()
            .entries
            .len();
        assert!(ManifestWrite::write(&module).is_err());
        assert_eq!(
            fs::read_to_string(module.path.join("Package.md")).unwrap(),
            valid
        );
        for broken in [true, false] {
            let path = module.path.join("Package.md");
            let bad = "---\nsplat_kind: [\n---\n";
            if broken {
                fs::write(&path, bad).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
            let repair = ManifestWrite::write(&module).unwrap();
            assert_eq!(repair.replaced(), broken);
            let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
            assert!(catalogue.manifest_problems.is_empty());
            assert_eq!(catalogue.entries.len(), count);
            assert_eq!(catalogue.entries[&module.id].entry.name, "Test");
            assert_eq!(
                catalogue.entries[&module.id].entry.fields["splat_namespace"].as_str(),
                Some("test")
            );
            assert_eq!(
                crate::library::local_module(&module.path).unwrap().id,
                module.id
            );
            if broken {
                repair.undo().unwrap();
                assert_eq!(fs::read_to_string(&path).unwrap(), bad);
                let repair = ManifestWrite::write(&module).unwrap();
                fs::write(
                    &path,
                    format!("{}\nExternal change.\n", repair.write.written()),
                )
                .unwrap();
                assert!(repair.undo().is_err());
            }
        }
    }

    #[test]
    fn broken_or_deleted_package_manifest_keeps_entries_and_reports_repair() {
        let temp = tempfile::tempdir().unwrap();
        let module = Module {
            id: Uuid::new_v4(),
            name: "Test".into(),
            path: temp.path().into(),
        };
        let text = note_text("Wolf", "creature", None);
        let id = Entry::parse("Wolf.md", &text).unwrap().id;
        fs::write(temp.path().join("Wolf.md"), text).unwrap();
        let manifest = temp.path().join("Package.md");
        let before = splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: {}\nsplat_kind: package\nsplat_name: Test\nsplat_namespace: test\n",
                module.id
            ),
            "",
        )
        .expect("schema-2 fixture");
        fs::write(&manifest, "---\nsplat_id: [\n---\n").unwrap();
        for deleted in [false, true] {
            if deleted {
                fs::remove_file(&manifest).unwrap();
            }
            let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
            assert_eq!(catalogue.entries[&id].owner, module.id);
            assert!(
                catalogue.manifest_problems[&module.id].contains(if deleted {
                    "deleted"
                } else {
                    "cannot be read"
                })
            );
            assert!(
                catalogue
                    .closure(&[PackageSelection::all(None, module.id)], Uuid::new_v4())
                    .direct
                    .contains(&id)
            );
        }
        fs::write(&manifest, before).unwrap();
        assert!(
            Catalogue::load(&[module], None)
                .unwrap()
                .manifest_problems
                .is_empty()
        );
    }

    #[test]
    fn unreadable_package_note_keeps_its_id_path_and_file_line() {
        let temp = tempfile::tempdir().unwrap();
        let module = Module {
            id: Uuid::new_v4(),
            name: "Test".into(),
            path: temp.path().into(),
        };
        fs::write(
            module.path.join("Package.md"),
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {}\nsplat_kind: package\nsplat_name: Test\nsplat_namespace: test\n",
                    module.id
                ),
                "",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        let id = Uuid::new_v4();
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: '{id}' # keep identity\nsplat_kind: [\nsplat_key: test:creatures/wolf\n---\n"
        );
        fs::write(module.path.join("Wolf.md"), &text).unwrap();
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None).unwrap();
        let note = &catalogue.unreadable[&id];
        assert_eq!(note.path, module.path.join("Wolf.md"));
        assert_eq!(note.word, "Wolf.md cannot be read (line 4)");
        assert!(!catalogue.entries.contains_key(&id));
        assert_eq!(
            catalogue
                .unreadable_ref(&EntryRef {
                    key: Some("test:creatures/wolf".into()),
                    id: None,
                    link: None,
                })
                .unwrap()
                .path,
            note.path
        );
        assert_eq!(note_id(&format!("No front matter\nsplat_id: {id}")), None);
        assert_eq!(
            note_id(&format!("---\nsplat_id: [\n---\nsplat_id: {id}")),
            None
        );
        // An id without hyphens, in upper case, beside a broken property.
        let simple = id.simple().to_string().to_uppercase();
        assert_eq!(
            note_id(&format!("---\nsplat_id: {simple}\nsplat_name: [\n---\n")),
            Some(id)
        );
        assert_eq!(note_id("---\nsplat_id: [\nsplat_name: x\n---\n"), None);
    }

    #[test]
    fn copied_aboleth_keeps_book_stats_in_readable_tables() {
        let catalogue = Catalogue::load(&[], None).unwrap();
        let entry = catalogue
            .entries
            .values()
            .find(|e| e.entry.name == "Aboleth" && e.entry.kind == "creature")
            .unwrap()
            .entry
            .clone();
        let source = CopySource {
            text: catalogue.text_of(entry.id).unwrap(),
            entry,
            root: None,
            campaign: None,
        };
        let temp = tempfile::tempdir().unwrap();
        let plan =
            CopyPlan::prepare(&source, temp.path(), None, "Watch Aboleth", "", &catalogue).unwrap();
        let copied = Entry::parse(&plan.relative, &plan.text).unwrap();
        assert!(plan.text.contains("| Hit Points | 150 (20d10 + 40) |"));
        assert!(plan.text.contains("| Speed | 10 ft., Swim 40 ft. |"));
        assert!(plan.text.contains("| Size | Large |"));
        for key in ["splat_creature", "splat_stats"] {
            assert_eq!(copied.fields.get(key), source.entry.fields.get(key));
            assert!(
                !plan
                    .text
                    .split("\n---")
                    .next()
                    .unwrap()
                    .contains(&format!("{key}:"))
            );
            assert!(!copied.body.contains(&format!("path={key} ")));
        }
        assert!(
            copied
                .body
                .contains("The aboleth can breathe air and water.")
        );
    }
    fn entry(name: &str, kind: &str) -> Entry {
        Entry::parse(&format!("{name}.md"), &note_text(name, kind, None)).unwrap()
    }
    use crate::test_support::{temp_campaign, with_document};

    fn campaign(path: &std::path::Path) -> Campaign {
        let campaign = Campaign::local(Uuid::new_v4(), "Test campaign", path);
        with_document(campaign)
    }

    #[test]
    fn concurrent_campaign_reads_both_see_the_converted_roster() {
        let (dir, _) = temp_campaign(campaign);
        let path = "Bridge.md";
        let old = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Bridge\n---\n\n\
             ## Roster\n\n| Side | Creature | Name | Changes | Note |\n\
             | --- | --- | --- | --- | --- |\n| enemies | [[Rook]] | | | |\n",
            Uuid::new_v4()
        );
        fs::write(dir.path().join(path), old).unwrap();
        let spell = include_str!("../tests/fixtures/writer/spell.md");
        let former_spell = spell.replace("## Description\n\n", "");
        let changed_spell = former_spell.replace("000000000001", "000000000002");
        fs::write(dir.path().join("Glow.md"), &former_spell).unwrap();
        fs::write(dir.path().join("Flame.md"), &changed_spell).unwrap();
        // Both loaders read the old file before the first finishes converting it.
        let pending = content::read_folder(dir.path()).unwrap();
        let first = read_campaign_folder(dir.path()).unwrap();
        let second = finish_campaign_read(dir.path(), pending).unwrap();
        assert!(
            first
                .text(path)
                .unwrap()
                .contains("| enemies | 1 | [[Rook]]")
        );
        assert_eq!(second.text(path), first.text(path));
        assert_eq!(first.text("Glow.md"), Some(spell));
        assert_eq!(second.text("Glow.md"), Some(spell));
        // A sync has put the old spell back, with a change. The outstanding
        // conversion must refuse it. A fresh load keeps the words and upgrades it.
        let before = content::read_folder(dir.path()).unwrap();
        fs::write(dir.path().join("Flame.md"), &changed_spell).unwrap();
        let waiting = content::read_folder(dir.path()).unwrap();
        let outside = changed_spell.replace("Keep this prose.", "My new words.");
        fs::write(dir.path().join("Flame.md"), &outside).unwrap();
        let refused = splat_campaign::former::convert(dir.path(), &waiting);
        assert_eq!(refused.changed, 0);
        assert_eq!(refused.kept[0].0, "Flame.md");
        assert_eq!(
            fs::read_to_string(dir.path().join("Flame.md")).unwrap(),
            outside
        );
        let fresh = read_campaign_folder(dir.path()).unwrap();
        assert_eq!(fresh.text("Glow.md"), before.text("Glow.md"));
        assert_eq!(
            fresh.note("Flame.md").unwrap().spell().unwrap().description,
            "My new words."
        );
    }

    #[test]
    fn fmt_f1_readable_requirements_resolve_or_stay_flagged() {
        let (dir, campaign) = temp_campaign(campaign);
        fs::create_dir(dir.path().join("Rules")).unwrap();
        let target = note_text("Beacon", "rule", None);
        let target_id = note_id(&target).unwrap();
        fs::write(dir.path().join("Rules/Beacon.md"), target).unwrap();
        let source = patch_fields(
            &note_text("Rook", "rule", None),
            &[(
                "splat_requires",
                Some(Value::Sequence(vec!["[[Rules/Beacon|Beacon]]".into()])),
            )],
        )
        .unwrap();
        let source_id = note_id(&source).unwrap();
        fs::write(dir.path().join("Rook.md"), &source).unwrap();
        let cat = Catalogue::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            content::required_references(&cat.entries[&source_id].entry)
                .or_stop()
                .unwrap(),
            [Reference::Id(target_id)]
        );
        assert!(cat.entries[&source_id].entry.flags.is_empty());
        let copy_source = CopySource {
            entry: Entry::parse("Rook.md", &source).unwrap(),
            text: source.clone(),
            root: Some(dir.path().into()),
            campaign: Some(campaign.clone()),
        };
        let destination = tempfile::tempdir().unwrap();
        let plan = CopyPlan::review(
            &copy_source,
            destination.path(),
            None,
            "Rook copy",
            "",
            &cat,
        )
        .unwrap();
        assert_eq!(plan.shared.len(), 1);
        let copied = plan.save().unwrap();
        let dependency = Entry::parse(
            "Beacon.md",
            &fs::read_to_string(destination.path().join("Beacon.md")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            content::required_references(&copied).or_stop().unwrap(),
            [Reference::Id(dependency.id)]
        );
        fs::remove_file(dir.path().join("Rules/Beacon.md")).unwrap();
        let cat = Catalogue::load(&[], Some(&campaign)).unwrap();
        assert!(
            content::required_references(&cat.entries[&source_id].entry)
                .or_stop()
                .is_err()
        );
        assert_eq!(cat.entries[&source_id].entry.flags.len(), 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("Rook.md")).unwrap(),
            source
        );
        // #1087: the load reads each requirement by one lookup in its one index, so the
        // entries it visits grow by a constant for each note, not by the count of notes.
        let visits = |notes: usize| {
            let dir = tempfile::tempdir().unwrap();
            let campaign = super::tests::campaign(dir.path());
            fs::create_dir(dir.path().join("Rules")).unwrap();
            let beacon = note_text("Beacon", "rule", None);
            let beacon_id = note_id(&beacon).unwrap();
            fs::write(dir.path().join("Rules/Beacon.md"), beacon).unwrap();
            for n in 0..notes {
                // One text, as Obsidian writes a text property.
                let text = note_text(&format!("Rook {n}"), "rule", None).replacen(
                    "---\n",
                    "---\nsplat_requires: '[[Rules/Beacon]]'\n",
                    1,
                );
                fs::write(dir.path().join(format!("Rook {n}.md")), text).unwrap();
            }
            content::formats::READABLE_VISITS.with(|count| count.set(0));
            let cat = Catalogue::load(&[], Some(&campaign)).unwrap();
            let visits = content::formats::READABLE_VISITS.with(std::cell::Cell::get);
            let rooks: Vec<_> = cat
                .entries
                .values()
                .filter(|item| item.entry.name.starts_with("Rook "))
                .collect();
            assert_eq!(rooks.len(), notes);
            for rook in rooks {
                assert_eq!(
                    content::required_references(&rook.entry).or_stop(),
                    Ok(vec![Reference::Id(beacon_id)])
                );
            }
            visits
        };
        let (few, many) = (visits(20), visits(200));
        assert!(
            many - few <= 8 * 180,
            "{few} entries visited for 20 notes, {many} for 200"
        );
    }
    fn require(entry: &mut Entry, id: Uuid) {
        entry.fields.insert(
            "splat_requires".into(),
            serde_yaml_ng::to_value(vec![EntryRef::id(id)]).unwrap(),
        );
    }
    #[test]
    fn sharing_reconnects_dependencies_and_checks_every_source_before_writing() {
        let temp = tempfile::tempdir().unwrap();
        let source_root = temp.path().join("campaign");
        let destination = temp.path().join("package");
        fs::create_dir_all(&source_root).unwrap();
        fs::create_dir_all(&destination).unwrap();
        let owner = Uuid::new_v4();
        let dependency_text = note_text("Captain Varra", "creature", None);
        let dependency = Entry::parse("Captain Varra.md", &dependency_text).unwrap();
        let source_text = patch_fields(
            &note_text("Watch Orders", "rule", None),
            &[(
                "splat_requires",
                Some(serde_yaml_ng::to_value(vec![EntryRef::id(dependency.id)]).unwrap()),
            )],
        )
        .unwrap();
        let source_entry = Entry::parse("Watch Orders.md", &source_text).unwrap();
        let mut catalogue = Catalogue::default();
        for (entry, text) in [
            (&source_entry, &source_text),
            (&dependency, &dependency_text),
        ] {
            let path = source_root.join(&entry.path);
            fs::write(&path, text).unwrap();
            catalogue
                .files
                .insert(entry.id, (path, text.as_str().into()));
            catalogue.insert(entry.clone(), owner, true).unwrap();
        }
        let source = CopySource {
            entry: source_entry.clone(),
            text: source_text.clone(),
            root: Some(source_root.clone()),
            campaign: None,
        };
        assert!(
            CopyPlan::prepare(
                &source,
                &destination,
                None,
                "Watch Orders",
                "Watch",
                &catalogue
            )
            .is_err()
        );
        let plan = CopyPlan::review(
            &source,
            &destination,
            None,
            "Watch Orders",
            "Watch",
            &catalogue,
        )
        .unwrap();
        fs::write(
            source_root.join(&dependency.path),
            format!("{dependency_text}\nExternal change"),
        )
        .unwrap();
        assert!(plan.save().is_err());
        assert!(!destination.join("Watch/Watch Orders.md").exists());
        assert!(!destination.join("Watch/Captain Varra.md").exists());
        fs::write(source_root.join(&dependency.path), &dependency_text).unwrap();
        let (copied, act) = plan.save_act().unwrap();
        let copied_dependency = Entry::parse(
            "Watch/Captain Varra.md",
            &fs::read_to_string(destination.join("Watch/Captain Varra.md")).unwrap(),
        )
        .unwrap();
        assert_ne!(copied_dependency.id, dependency.id);
        assert_ne!(copied.id, source_entry.id);
        assert_eq!(
            content::required_references(&copied).or_stop().unwrap(),
            vec![Reference::Id(copied_dependency.id)]
        );
        assert_eq!(
            fs::read_to_string(source_root.join(&source_entry.path)).unwrap(),
            source_text
        );
        assert_eq!(
            fs::read_to_string(source_root.join(&dependency.path)).unwrap(),
            dependency_text
        );
        let other = destination.join("Other.md");
        fs::write(&other, "Other words").unwrap();
        let dependency_file = destination.join("Watch/Captain Varra.md");
        let saved = fs::read(&dependency_file).unwrap();
        fs::write(&dependency_file, "Updated outside").unwrap();
        assert!(
            act.undo().unwrap_err().contains("Captain Varra.md"),
            "Name the changed dependency"
        );
        fs::write(&dependency_file, saved).unwrap();
        act.undo().unwrap();
        assert!(
            !destination.join("Watch/Watch Orders.md").exists() && !dependency_file.exists(),
            "Undo removes the whole shared copy"
        );
        assert_eq!(
            fs::read_to_string(other).unwrap(),
            "Other words",
            "Undo leaves the unrelated note"
        );
    }

    #[test]
    fn sharing_follows_a_cycle_once_and_copies_the_public_intermediates() {
        use content::formats::{READABLE_VISITS, Readable};

        let dir = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut catalogue = Catalogue::default();
        let owner = Uuid::new_v4();
        let mut note = |name: &str, target: &str, private| {
            let text = patch_fields(
                &note_text(name, "rule", None),
                &[(
                    "splat_requires",
                    Some(Value::Sequence(vec![format!("[[{target}]]").into()])),
                )],
            )
            .unwrap();
            let entry = Entry::parse(&format!("{name}.md"), &text).unwrap();
            let path = dir.path().join(&entry.path);
            fs::write(&path, &text).unwrap();
            catalogue
                .files
                .insert(entry.id, (path, text.as_str().into()));
            catalogue.insert(entry.clone(), owner, private).unwrap();
            CopySource {
                entry,
                text,
                root: Some(dir.path().into()),
                campaign: None,
            }
        };
        let source = note("Orders", "Watch", false);
        note("Watch", "Route", false);
        note("Route", "Hideout", false);
        note("Hideout", "Orders", true);
        catalogue.links = Readable::new(catalogue.entries.values().map(|e| &e.entry));
        let before = READABLE_VISITS.get();
        let plan =
            CopyPlan::review(&source, destination.path(), None, "Copy", "", &catalogue).unwrap();
        assert!(
            READABLE_VISITS.get() - before <= 2 * catalogue.entries.len(),
            "Resolve each link once and index each replacement once"
        );
        let mut next = plan.save().unwrap();
        for name in ["Watch", "Route", "Hideout", "Copy"] {
            let path = format!("{name}.md");
            let text = fs::read_to_string(destination.path().join(&path)).unwrap();
            let target = Entry::parse(&path, &text).unwrap();
            assert_eq!(
                content::required_references(&next).or_stop().unwrap(),
                [Reference::Id(target.id)],
                "Each copied link points to the next file in the cycle"
            );
            next = target;
        }
    }

    #[test]
    fn i19_source_change_replaces_a_named_link_and_its_backup_together() {
        let mut old = entry("Wolf", "creature");
        old.key = Some("test:creatures/wolf".into());
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Wolves\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | [Wolf](splat:test:creatures/wolf) %% splat id={} %% | | HP +5 | keep |\n",
            Uuid::new_v4(),
            old.id
        );
        let new_id = Uuid::new_v4();
        let changed = redirect_reference(&source, &old, new_id).unwrap();
        let parsed = Entry::parse("Wolves.md", &changed).unwrap();
        let creature = &parsed.fields["splat_encounter_group"]["members"][0]["creature"];
        assert_eq!(creature["id"], Value::from(new_id.to_string()));
        assert!(!changed.contains("test:creatures/wolf"));
        assert!(changed.contains("HP +5 | keep"));
    }

    #[test]
    fn reconnecting_a_related_entry_preserves_prose_and_unrelated_fields() {
        let mut old = entry("Captain Varra", "creature");
        old.path = "Docks/Captain.md".into();
        let original = splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: rule\nsplat_name: Ash Exposure\nsplat_rule: {{}}\nsplat_reading:\n  title: Ash Exposure\n  summary: Keep these words.\n  related:\n    {}: Read Captain Varra\n", Uuid::new_v4(), old.id), "\nCaptain Varra keeps her name here.\n").expect("schema-2 fixture");
        // A property that a person typed keeps its quotes; the writer would drop them.
        let original = original.replacen("---\n\n", "custom: 'keep the quotes'\n---\n\n", 1);
        let new_id = Uuid::new_v4();
        let changed = redirect_reference(&original, &old, new_id).unwrap();
        assert!(changed.contains(&new_id.to_string()));
        assert!(!changed.contains(&old.id.to_string()));
        assert!(changed.contains("custom: 'keep the quotes'"));
        assert!(changed.contains("Captain Varra keeps her name here.\n"));

        // Both notes have the same name. The path and the bare name must
        // still point to different notes after a single batch redirect.
        let mut other = old.clone();
        other.id = Uuid::new_v4();
        other.path = "Harbour/Watch.md".into();
        let other_id = Uuid::new_v4();
        let text = format!("{original}\n[[Captain Varra]] and [[Harbour/Watch#Docks|the watch]]\n");
        let redirects = Redirects::new([(&old, new_id), (&other, other_id)]);
        let batch = redirects.apply(&text).unwrap();
        assert!(
            batch.contains(&format!(
                "[[{new_id}|Captain Varra]] and [[{other_id}#Docks|the watch]]"
            )) && batch
                == redirect_reference(
                    &redirect_reference(&text, &old, new_id).unwrap(),
                    &other,
                    other_id
                )
                .unwrap(),
            "copy-link-order: preserve the first name match and each explicit path"
        );
        // All the World reference shapes follow the copy. An unrelated free-text
        // property and the custom relationship's label are the DM's words.
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Watch\nsplat_type: organization\nsplat_leader: Captain Varra\nsplat_allies: ['[[Harbour/Watch]]', Stranger]\nsplat_relationships: ['Advised by [[Docks/Captain|the captain]]']\nsplat_category: Captain Varra\n---\n",
            Uuid::new_v4()
        );
        let batch = redirects.apply(&text).unwrap();
        let note = Entry::parse("Watch.md", &batch).unwrap();
        let world = &note.fields["splat_world"];
        assert_eq!(world["leader"]["id"], Value::from(new_id.to_string()));
        assert_eq!(world["allies"][0], Value::from(other_id.to_string()));
        assert_eq!(world["allies"][1], Value::from("Stranger"));
        assert_eq!(
            world["relationships"][0],
            Value::from(format!("Advised by [[{new_id}|the captain]]"))
        );
        assert_eq!(world["category"], Value::from("Captain Varra"));
        let self_link = text.replace("Docks/Captain", "Watch");
        let source = Entry::parse("Watch.md", &self_link).unwrap();
        let (copy_id, copied) = fresh_copy(&self_link, &source, "New Watch").unwrap();
        assert!(copied.contains(&format!("Advised by [[{copy_id}|the captain]]")));
        assert!(
            copied.contains("[[Harbour/Watch]]"),
            "A different file keeps its link"
        );
    }

    #[test]
    fn selections_keep_dependency_reasons_and_optional_entries_separate() {
        let owner = Uuid::new_v4();
        let mut cat = Catalogue::default();
        let mut manifest = entry("Module", "rule");
        manifest.kind = "package".into();
        manifest.id = owner;
        cat.insert(manifest, owner, false).unwrap();
        let dep = entry("Required spell", "spell");
        let dep_id = dep.id;
        let optional = entry("Optional item", "item");
        let optional_id = optional.id;
        let mut creature = entry("Creature", "creature");
        let creature_id = creature.id;
        require(&mut creature, dep_id);
        creature.fields.insert(
            "splat_optional".into(),
            serde_yaml_ng::to_value(vec![EntryRef::id(optional_id)]).unwrap(),
        );
        cat.insert(dep, owner, false).unwrap();
        cat.insert(optional, owner, false).unwrap();
        cat.insert(creature, owner, false).unwrap();
        cat.modules.push(ModuleIndex {
            id: owner,
            name: "Module".into(),
            entries: vec![creature_id, dep_id, optional_id],
            private: false,
        });
        let selection = vec![PackageSelection {
            name: None,
            package: EntryRef::id(owner),
            selection: Selection::Selected {
                entries: vec![EntryRef::id(creature_id)],
            },
        }];
        let closure = cat.closure(&selection, Uuid::new_v4());
        assert_eq!(closure.direct, BTreeSet::from([creature_id]));
        assert_eq!(
            closure.required[&dep_id],
            BTreeSet::from(["Creature".into()])
        );
        assert!(!closure.required.contains_key(&optional_id));
        assert!(closure.errors.is_empty());
        let private = entry("Private spell", "spell");
        let private_id = private.id;
        cat.insert(private, Uuid::new_v4(), true).unwrap();
        require(
            &mut cat.entries.get_mut(&optional_id).unwrap().entry,
            private_id,
        );
        let mut live = closure;
        let mut graph = Dependencies::new(&cat);
        graph.reset(&live, &cat);
        graph.tick(&cat, &mut live, optional_id, true);
        assert!(
            live.errors
                .iter()
                .any(|e| e.contains("requires private campaign content")),
            "private target remains unavailable"
        );
        graph.tick(&cat, &mut live, optional_id, false);
        assert!(
            live.errors.is_empty(),
            "the private target fault ends with its source"
        );
        let later = entry("Later addition", "item");
        let later_id = later.id;
        cat.insert(later, owner, false).unwrap();
        cat.modules[0].entries.push(later_id);
        assert!(
            !cat.closure(&selection, Uuid::new_v4())
                .direct
                .contains(&later_id)
        );
        let all = cat.closure(&[PackageSelection::all(None, owner)], Uuid::new_v4());
        assert!(all.direct.contains(&optional_id));
        assert!(all.direct.contains(&later_id));
        let unavailable = cat.closure(
            &[PackageSelection::all(None, Uuid::new_v4())],
            Uuid::new_v4(),
        );
        assert_eq!(unavailable.errors.len(), 1);
    }
    #[test]
    fn private_rule_groups_report_cycles() {
        let owner = Uuid::new_v4();
        let mut cat = Catalogue::default();
        let mut a = entry("Group A", "rule_group");
        let a_id = a.id;
        let mut b = entry("Group B", "rule_group");
        let b_id = b.id;
        require(&mut a, b_id);
        require(&mut b, a_id);
        cat.insert(a, owner, true).unwrap();
        cat.insert(b, owner, true).unwrap();
        let closure = cat.closure(&[], owner);
        assert!(closure.errors.iter().any(|e| e.contains("cycle")));
    }

    #[test]
    fn package_dependency_choices_follow_reachable_entries() {
        check_cycle_choices("rule_group");
        check_cycle_choices("rule");
    }

    fn check_cycle_choices(second_group_kind: &str) {
        let owner = Uuid::from_u128(100);
        let [left, right, first, second, self_link] = [1, 2, 3, 4, 5].map(Uuid::from_u128);
        let mut catalogue = Catalogue::default();
        let mut manifest = entry("Module", "rule");
        manifest.id = owner;
        manifest.kind = "package".into();
        catalogue.insert(manifest, owner, false).unwrap();
        catalogue.modules.push(ModuleIndex {
            id: owner,
            name: "Module".into(),
            entries: vec![left, right, first, second, self_link],
            private: false,
        });
        for (id, name, kind, target) in [
            (left, "Left", "rule", first),
            (right, "Right", "rule", first),
            (first, "First group", "rule_group", second),
            (second, "Second group", second_group_kind, first),
            (self_link, "Self link", "rule_group", self_link),
        ] {
            let mut note = entry(name, kind);
            note.id = id;
            require(&mut note, target);
            catalogue.insert(note, owner, false).unwrap();
        }

        let cycle = second_group_kind == "rule_group";
        let mut live = Closure::default();
        let mut dependencies = Dependencies::new(&catalogue);
        for (id, checked, direct, required, first_users, has_cycle) in [
            (
                left,
                true,
                &[left][..],
                &[first, second][..],
                &[left, second][..],
                cycle,
            ),
            (
                right,
                true,
                &[left, right],
                &[first, second],
                &[left, right, second],
                cycle,
            ),
            (
                left,
                false,
                &[right],
                &[first, second],
                &[right, second],
                cycle,
            ),
            (
                first,
                true,
                &[right, first],
                &[second],
                &[right, second],
                cycle,
            ),
            (right, false, &[first], &[second], &[second], cycle),
            (first, false, &[], &[], &[], false),
            (self_link, true, &[self_link], &[], &[], true),
            (self_link, false, &[], &[], &[], false),
        ] {
            let selection = PackageSelection {
                name: None,
                package: EntryRef::id(owner),
                selection: Selection::Selected {
                    entries: direct.iter().copied().map(EntryRef::id).collect(),
                },
            };
            let loaded = catalogue.closure(&[selection], owner);
            dependencies.tick(&catalogue, &mut live, id, checked);
            let errors: &[_] = if has_cycle {
                &["Rule-group dependency cycle. Repair the group references."]
            } else {
                &[]
            };
            for (source, actual) in [("checkbox", &live), ("load", &loaded)] {
                let context = format!("{source}, {second_group_kind}, {id}, checked {checked}");
                assert!(
                    actual.direct.iter().copied().eq(direct.iter().copied()),
                    "{context}"
                );
                assert!(
                    actual.required.keys().copied().eq(required.iter().copied()),
                    "{context}"
                );
                assert!(
                    actual
                        .users
                        .get(&first)
                        .into_iter()
                        .flatten()
                        .copied()
                        .eq(first_users.iter().copied()),
                    "{context}"
                );
                assert_eq!(actual.errors, errors, "{context}");
            }
            if checked && id == right {
                dependencies.reset(&loaded, &catalogue);
            }
        }
    }
    #[test]
    fn patch_preserves_unrelated_frontmatter_comments_and_body() {
        let text = "---\r\n# owner comment\r\nsplat_id: old\r\ntags: [one, two] # keep\r\nsplat_packages:\r\n  - package: {key: 'old:module'}\r\n    selection: {mode: all}\r\ncustom: |\r\n  Keep this text\r\n---\r\n# Body\r\nUnchanged.\r\n";
        let patched = content::patch_fields(
            text,
            &[
                ("splat_id", Some("new".into())),
                ("splat_packages", Some(Value::Sequence(vec![]))),
            ],
        )
        .unwrap();
        assert!(patched.contains("# owner comment\r\n"));
        assert!(patched.contains("tags: [one, two] # keep\r\n"));
        assert!(patched.contains("custom: |\r\n  Keep this text\r\n"));
        assert!(patched.ends_with("---\r\n# Body\r\nUnchanged.\r\n"));
        assert!(!patched.contains("old:module"));
    }
    #[test]
    fn invalid_campaign_note_can_be_repaired_without_losing_manifest() {
        let (temp, campaign) = temp_campaign(campaign);
        let mut doc = CampaignDocument::load(&campaign).unwrap();
        doc.save().unwrap();
        fs::write(temp.path().join("Broken.md"), "---\nsplat_id: [\n---\n").unwrap();
        let loaded = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(loaded.selections, doc.selections);
        let bad = fs::read_to_string(temp.path().join("Broken.md")).unwrap();
        let fixed = note_text("Repaired", "item", None);
        crate::test_support::write_note_fixture(temp.path(), "Broken.md", Some(&bad), &fixed)
            .unwrap();
        assert!(content::read_directory(temp.path()).unwrap().1.is_empty());
    }
    #[test]
    fn manifest_mismatch_names_what_to_repair() {
        let temp = tempfile::tempdir().unwrap();
        let registered = campaign(temp.path());
        CampaignDocument::load(&registered).unwrap().save().unwrap();
        let stale = campaign(temp.path());
        let error = CampaignDocument::load(&stale).err().unwrap();
        for detail in [
            stale.name,
            stale.id.to_string(),
            registered.id.to_string(),
            "Campaign.md".into(),
            temp.path().display().to_string(),
        ] {
            assert!(error.contains(&detail), "{detail} missing from: {error}");
        }
    }
    #[test]
    fn invalid_notes_prevent_creation_of_a_second_manifest() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("Campaign.md"), "---\nsplat_id: [\n---\n").unwrap();
        assert!(CampaignDocument::load(&campaign(temp.path())).is_err());
    }
    #[test]
    fn unrelated_parse_errors_do_not_block_independent_copy() {
        let temp = tempfile::tempdir().unwrap();
        let text = note_text("Item", "item", None);
        let source = CopySource {
            entry: Entry::parse("Item.md", &text).unwrap(),
            text,
            root: None,
            campaign: None,
        };
        let mut catalogue = Catalogue::default();
        catalogue.errors.push("Unrelated invalid note".into());
        assert!(CopyPlan::prepare(&source, temp.path(), None, "Copy", "", &catalogue).is_ok());
    }
    #[test]
    fn campaign_selection_save_preserves_notes_and_rejects_external_edits() {
        let (temp, campaign) = temp_campaign(campaign);
        let mut doc = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(doc.selections.len(), 1);
        doc.save().unwrap();
        let original_choices = doc.selections;
        let saved = fs::read_to_string(temp.path().join("Campaign.md")).unwrap();
        assert_eq!(Entry::parse("Campaign.md", &saved).unwrap().id, campaign.id);
        let mut doc = CampaignDocument::load(&campaign).unwrap();
        doc.selections.clear();
        fs::write(
            temp.path().join("Campaign.md"),
            format!("{saved}\nExternal note"),
        )
        .unwrap();
        assert!(doc.save().is_err());
        assert!(
            fs::read_to_string(temp.path().join("Campaign.md"))
                .unwrap()
                .ends_with("External note")
        );
        // A hand edit can end at the checkbox or leave out the space before the name.
        // Keep the valid choice and report each bad line once, including a disabled unknown name.
        let edited = saved.replacen(
            "## Packages",
            "## Packages\n\n- [x]\n* [X]é\n+ [ ] Missing package\n\n~~~\n- [x] Example\n~~~",
            1,
        );
        let path = temp.path().join("Campaign.md");
        fs::write(&path, &edited).unwrap();
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let entry = &catalogue.entries[&campaign.id].entry;
        assert_eq!(
            entry
                .flags
                .iter()
                .map(|flag| edited.lines().nth(flag.line - 1))
                .collect::<Vec<_>>(),
            [Some("- [x]"), Some("* [X]é"), Some("+ [ ] Missing package")]
        );
        assert_eq!(
            CampaignDocument::load(&campaign).unwrap().selections,
            original_choices
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    }

    #[test]
    fn campaign_package_choices_save_and_reopen_by_task_identity() {
        let (_temp, campaign) = temp_campaign(campaign);
        let path = campaign.path.join("Campaign.md");
        let text = fs::read_to_string(&path).unwrap();
        let head = text.split_once("## Packages").unwrap().0;
        let section = format!("{head}## Packages\n\n");
        let folders = tempfile::tempdir().unwrap();
        let registered = [
            ("book", "Book", 0xabc1),
            ("guide", "Guide", 0xabc2),
            ("other", "Guide", 0xabc3),
        ]
        .map(|(namespace, name, id)| {
            let folder = folders.path().join(namespace);
            write_package(
                &folder,
                namespace,
                name,
                "dnd2024:package",
                Uuid::from_u128(id),
            );
            crate::library::local_module(&folder).unwrap()
        });
        let [book, guide, _] = registered.each_ref().map(|module| module.id);
        let unique = &registered[..2];
        let book_grant = PackageSelection::all(Some("Book".into()), book);
        let guide_grant = PackageSelection::all(Some("Guide".into()), guide);
        let guide_subset = PackageSelection {
            selection: Selection::Selected {
                entries: vec![EntryRef::id(book)],
            },
            ..guide_grant.clone()
        };
        let builtin = builtin_manifest();
        let builtin_grant = PackageSelection::all(Some(builtin.name.clone()), builtin.id);

        let check_saved =
            |case: &str, modules: &[Module], doc: &CampaignDocument, after: &str, grants| {
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    format!("{section}{after}"),
                    "{case}: saved Markdown"
                );
                let reopened = CampaignDocument::load_with_modules(&campaign, modules).unwrap();
                assert_eq!(reopened.selections, grants, "{case}: reopened grants");
                assert_eq!(
                    doc.selections, reopened.selections,
                    "{case}: saved choices agree with reopening"
                );
            };
        let check_save = |case: &str, modules, tasks: &str, choices, after: &str, grants| {
            fs::write(&path, format!("{section}{tasks}")).unwrap();
            let mut doc = CampaignDocument::load_with_modules(&campaign, modules).unwrap();
            doc.selections = choices;
            doc.save().unwrap_or_else(|error| panic!("{case}: {error}"));
            check_saved(case, modules, &doc, after, grants);
            doc
        };

        let book_on = format!("- [x] Book ^{book}\n");
        let book_off = format!("- [ ] Book ^{book}\n");
        let named = "- [x] Guide\n  - Only:   [[Goblin]]\n";
        let explicit = format!("- [x] Guide ^{}\n", guide.to_string().to_uppercase());
        let guide_by_name = format!("- [x] Guide\n- [ ] Guide ^{guide}\n  - Only: [[Goblin]]\n");
        let book_first =
            format!("- [ ] Guide\n  - Only:   [[Goblin]]\n{book_on}- [x] Guide ^{guide}\n");
        let select_ambiguous = format!("{named}{book_off}- [x] Guide ^{guide}\n");
        let manual = format!(
            "{named}{explicit}  - Only:   [[{}]]\n",
            book.to_string().to_uppercase()
        );
        for (case, modules, tasks, choices, after, grants) in [
            (
                "unique enabled name beside a disabled ID",
                unique,
                format!("{guide_by_name}{book_on}"),
                vec![guide_grant.clone()],
                format!("{guide_by_name}{book_off}"),
                vec![guide_grant.clone()],
            ),
            (
                "disabled name does not change the saved order",
                unique,
                book_first.clone(),
                vec![
                    builtin_grant.clone(),
                    book_grant.clone(),
                    guide_grant.clone(),
                ],
                format!("{book_first}- [x] {} ^{}\n", builtin.name, builtin.id),
                vec![book_grant.clone(), guide_grant.clone(), builtin_grant],
            ),
            (
                "absent name",
                &registered[..1],
                format!("{named}{book_on}"),
                vec![],
                format!("{named}{book_off}"),
                vec![],
            ),
            (
                "ambiguous name",
                &registered[..],
                format!("{named}{book_on}"),
                vec![],
                format!("{named}{book_off}"),
                vec![],
            ),
            (
                "choose one ambiguous package by ID",
                &registered[..],
                format!("{named}{book_off}"),
                vec![guide_grant.clone()],
                select_ambiguous.clone(),
                vec![guide_grant.clone()],
            ),
            (
                "an unrelated save keeps both handwritten subsets",
                unique,
                format!("{manual}{book_on}"),
                vec![guide_subset.clone()],
                format!("{manual}{book_off}"),
                vec![guide_subset.clone()],
            ),
        ] {
            check_save(case, modules, &tasks, choices, &after, grants);
        }

        fs::write(&path, format!("{section}{select_ambiguous}")).unwrap();
        use_in_campaign(&campaign, book, "Book", None).unwrap();
        let added_book = format!("{named}{book_on}- [x] Guide ^{guide}\n");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{section}{added_book}"),
            "adding Book without a catalogue keeps both Guide tasks"
        );
        check_save(
            "the name resolves to the explicit package once the other Guide is gone",
            unique,
            &added_book,
            vec![guide_grant.clone()],
            &select_ambiguous,
            vec![guide_grant.clone()],
        );

        for (order, tasks, guide_lines) in [
            ("name before ID", format!("{named}{explicit}"), [1, 3]),
            ("ID before name", format!("{explicit}{named}"), [1, 2]),
        ] {
            let before = format!("{tasks}{book_on}");
            let after = format!("{tasks}{book_off}");
            let mut doc = check_save(
                order,
                unique,
                &before,
                vec![guide_grant.clone()],
                &after,
                vec![guide_grant.clone()],
            );

            doc.selections = vec![guide_subset.clone()];
            let reason = doc.save().unwrap_err();
            let [first, second] = guide_lines.map(|line| section.lines().count() + line);
            assert_eq!(
                reason,
                format!(
                    "Check Guide on lines {first} and {second} of Campaign.md. Keep one checked task before changing its entries."
                ),
                "{order}: refuse to narrow an ambiguous task"
            );
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{section}{after}"),
                "{order}: refusal leaves both tasks as written"
            );

            let cleared = after.replace("[x] Guide", "[ ] Guide");
            doc.selections.clear();
            doc.save()
                .unwrap_or_else(|error| panic!("{order}: {error}"));
            check_saved(order, unique, &doc, &cleared, vec![]);
        }
    }

    #[test]
    fn selection_narrowing_work_scales_with_subset_size() {
        let guide = Uuid::from_u128(1);
        for size in [50_000, 100_000] {
            let choices = |n: u128| {
                [PackageSelection {
                    package: EntryRef::id(guide),
                    name: None,
                    selection: Selection::Selected {
                        entries: (1..=n)
                            .map(|id| EntryRef::id(Uuid::from_u128(id)))
                            .collect(),
                    },
                }]
            };
            let saved = choices(size);
            for (n, narrower) in [(size, false), (size + 1, false), (size - 1, true)] {
                reference_work::MEMBERSHIP.set(0);
                reference_work::COMPARED.set(0);
                let actual = narrows(&saved, &choices(n));
                let work = reference_work::MEMBERSHIP.get() + reference_work::COMPARED.get();
                eprintln!("membership {size} -> {n}: {work}");
                assert_eq!(
                    (actual, work <= 2 * size as usize + 2),
                    (narrower, true),
                    "selection narrowing work at {size} -> {n}"
                );
            }
        }
    }
    #[test]
    fn a_built_in_that_names_itself_copies_and_the_copy_names_the_copy() {
        let catalogue = Catalogue::load(&[], None).unwrap();
        let temp = tempfile::tempdir().unwrap();
        // The entries a were-creature's curse, or a spell's own effect, makes refer to themselves.
        for key in [
            "creatures/werewolf",
            "creatures/wererat",
            "creatures/weretiger",
            "creatures/wereboar",
            "creatures/werebear",
            "creatures/ochre_jelly",
            "creatures/black_pudding",
            "creatures/shadow",
            "spells/foresight",
        ] {
            let key = format!("dnd2024:{key}");
            let indexed = catalogue
                .entries
                .values()
                .find(|e| e.entry.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("{key} is built in"));
            let name = &indexed.entry.name;
            let source = CopySource {
                entry: indexed.entry.clone(),
                text: catalogue.text_of(indexed.entry.id).unwrap(),
                root: None,
                campaign: None,
            };
            let plan = CopyPlan::prepare(
                &source,
                temp.path(),
                None,
                &format!("{name} copy"),
                "",
                &catalogue,
            )
            .unwrap_or_else(|e| panic!("{name}: {e}"));
            let copy = Entry::parse(&plan.relative, &plan.text).unwrap();
            assert_ne!(copy.id, indexed.entry.id);
            let own_key = indexed.entry.key.clone().unwrap();
            let references = content::required_references(&copy).or_stop().unwrap();
            assert!(
                !references.iter().any(|reference| match reference {
                    Reference::Key(key) => *key == own_key,
                    Reference::Id(id) => *id == indexed.entry.id,
                }),
                "{name} still refers to the original"
            );
        }
    }

    #[test]
    fn independent_copy_keeps_original_and_blocks_private_transitive_dependencies() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("module");
        fs::create_dir(&dest).unwrap();
        let private_owner = Uuid::new_v4();
        let module = Uuid::new_v4();
        let mut cat = Catalogue::default();
        let private = entry("Secret rule", "rule");
        let private_id = private.id;
        cat.insert(private, private_owner, true).unwrap();
        let mut shared = entry("Shared rule", "rule");
        let shared_id = shared.id;
        require(&mut shared, private_id);
        cat.insert(shared, module, false).unwrap();
        let mut original = entry("Original", "creature");
        require(&mut original, shared_id);
        let text = note_text("Original", "creature", None);
        let source = CopySource {
            entry: original.clone(),
            text,
            root: None,
            campaign: None,
        };
        let error = CopyPlan::prepare(&source, &dest, None, "Copy", "", &cat)
            .err()
            .unwrap();
        assert!(error.contains("Secret rule"));
        let text = note_text("Original", "creature", None);
        let original = Entry::parse("Original.md", &text).unwrap();
        let source = CopySource {
            entry: original.clone(),
            text,
            root: None,
            campaign: None,
        };
        let plan = CopyPlan::prepare(&source, &dest, None, "Copy", "", &cat).unwrap();
        let copy = plan.save().unwrap();
        assert_ne!(copy.id, original.id);
        assert!(copy.key.is_none());
        assert_eq!(
            copy.fields["splat_origin"]["id"].as_str(),
            Some(original.id.to_string().as_str())
        );
        assert!(
            content::validate(&[copy]).errors.is_empty(),
            "Copy provenance is optional"
        );
        assert!(plan.save().is_err());
    }
    #[test]
    fn a_copy_keeps_an_independent_heading_and_the_rest_of_the_prose() {
        let text = note_text("Wolf", "rule", None).replace("# Wolf", "# Road notes")
            + "\nWolf tracks.\n\n# Wolf\n";
        let source = CopySource {
            entry: Entry::parse("Wolf.md", &text).unwrap(),
            text,
            root: None,
            campaign: None,
        };
        let folder = tempfile::tempdir().unwrap();
        let plan = CopyPlan::prepare(
            &source,
            folder.path(),
            None,
            "Watch Wolf",
            "",
            &Catalogue::default(),
        )
        .unwrap();
        assert!(plan.text.contains("# Road notes"));
        assert!(plan.text.contains("Wolf tracks.\n\n# Wolf\n"));
        assert!(!plan.text.contains("# Watch Wolf"));
    }

    #[test]
    fn builtin_catalogue_and_guard_copy_use_one_owner_and_preserve_attribution() {
        let cat = Catalogue::load(&[], None).unwrap();
        assert_eq!(cat.modules.len(), 1);
        let guard = cat
            .entries
            .values()
            .find(|e| e.entry.key.as_deref() == Some("dnd2024:creatures/guard"))
            .unwrap();
        let source = CopySource {
            entry: guard.entry.clone(),
            text: content::definitions::source_file(&guard.entry.path)
                .unwrap()
                .into(),
            root: None,
            campaign: None,
        };
        let temp = tempfile::tempdir().unwrap();
        let plan = CopyPlan::prepare(
            &source,
            temp.path(),
            Some(Uuid::new_v4()),
            "Gate Guard",
            "",
            &cat,
        )
        .unwrap();
        let copy = plan.save().unwrap();
        assert_ne!(copy.id, guard.entry.id);
        assert!(plan.text.contains("\n# Gate Guard\n"));
        assert!(!plan.text.contains("\n# Guard\n"));
        assert!(plan.text.contains("HP 11 (2d8 + 2)"));
        assert!(plan.text.contains(content::builtin::ATTRIBUTION));
        let all = cat.closure(
            &[PackageSelection::all(None, builtin_manifest().id)],
            Uuid::new_v4(),
        );
        assert!(all.errors.is_empty(), "{:?}", all.errors);
    }
    #[test]
    fn private_character_pulls_shared_rules_without_explicit_package_selection() {
        let mut cat = Catalogue::build(&[], None, BTreeMap::new(), &[]).unwrap();
        let campaign = Uuid::new_v4();
        let spell = cat
            .resolve(&Reference::Key("dnd2024:spells/fire_bolt".into()))
            .unwrap();
        let mut character = entry("Imported character", "creature");
        require(&mut character, spell);
        cat.insert(character, campaign, true).unwrap();
        let closure = cat.closure(&[], campaign);
        assert!(closure.errors.is_empty(), "{:?}", closure.errors);
        assert!(closure.required.contains_key(&spell));
        assert!(!cat.entries[&spell].private);
        assert_eq!(cat.entries[&spell].owner, builtin_manifest().id);
    }
    fn write_package(folder: &Path, namespace: &str, name: &str, requires: &str, id: Uuid) {
        fs::create_dir(folder).unwrap();
        fs::write(
            folder.join("Package.md"),
            splat::content::formats::fixture("Fixture.md", &format!("splat_id: \"{id}\"\nsplat_kind: \"package\"\nsplat_key: \"{namespace}:package\"\nsplat_name: \"{name}\"\nsplat_namespace: \"{namespace}\"\nsplat_requires:\n  - key: \"{requires}\"\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
    }
    fn write_creature(folder: &Path, name: &str, requires: &str) {
        let text = content::formats::patch_model(
            &note_text(name, "creature", None),
            &[(
                "splat_requires",
                Some(
                    serde_yaml_ng::to_value(vec![EntryRef {
                        id: None,
                        key: Some(requires.into()),
                        link: None,
                    }])
                    .unwrap(),
                ),
            )],
        )
        .unwrap();
        fs::write(folder.join(format!("{name}.md")), text).unwrap();
    }
    #[test]
    fn iter_2_c_missing_member_names_its_owner_and_retained_name() {
        let owner = Uuid::new_v4();
        let missing = Uuid::new_v4();
        for (link, name) in [(Some("[[Scout]]"), Some("Scout")), (None, None)] {
            let mut cat = Catalogue::default();
            let mut group = entry("Lost Patrol", "encounter_group");
            group.fields.insert(
                "splat_encounter_group".into(),
                serde_yaml_ng::from_str::<Value>(&format!(
                    "members: [{{creature: {{id: {missing}{}}}}}]",
                    link.map_or(String::new(), |link| format!(", link: '{link}'"))
                ))
                .unwrap(),
            );
            cat.insert(group, owner, true).unwrap();
            let closure = cat.closure(&[], owner);
            assert_eq!(
                closure.errors,
                [name.map_or_else(
                    || "Lost Patrol needs a creature that cannot be found.".to_owned(),
                    |name| format!("Lost Patrol needs {name}, which was deleted.")
                )]
            );
            // M0044: the typed fault's parts: the one owner heads the words (no row in its
            // notes links the member here, so no line), then what it needs and why.
            let fault = closure.missing_dependencies[0].fault();
            assert_eq!(fault.place, Some(("Lost Patrol", None)));
            assert_eq!(
                fault.cause,
                name.map_or_else(
                    || "Needs a creature that is not in this campaign’s packages.".to_owned(),
                    |name| format!("Needs {name}, which was deleted.")
                )
            );
            // iter-24-B FJ6: Technical details labels the raw id with what it is.
            assert_eq!(
                closure
                    .missing_dependencies
                    .iter()
                    .map(MissingDependency::technical)
                    .collect::<Vec<_>>(),
                [format!("Missing creature id: {missing}")]
            );
        }
    }

    #[test]
    fn each_missing_package_and_entry_is_one_issue() {
        let temp = tempfile::tempdir().unwrap();
        let book = temp.path().join("Monster Manual");
        let id = Uuid::new_v4();
        write_package(&book, "book", "Monster Manual", "phb:package", id);
        write_creature(&book, "Arch-hag", "phb:spells/plane_shift");
        write_creature(&book, "Blue Slaad", "phb:spells/wish");
        write_creature(&book, "Cambion", "phb:spells/plane_shift");
        for name in ["Devil", "Elf", "Fiend", "Ghoul"] {
            write_creature(&book, name, "book:spells/lost");
        }
        let neighbour = temp.path().join("Players Handbook");
        write_package(
            &neighbour,
            "phb",
            "Player's Handbook (2024)",
            "dnd2024:package/srd",
            Uuid::new_v4(),
        );
        let modules = [Module {
            id,
            name: "Monster Manual".into(),
            path: book,
        }];
        let issues = || {
            Catalogue::load(&modules, None)
                .unwrap()
                .closure(&[PackageSelection::all(None, id)], Uuid::new_v4())
                .errors
        };
        let lost = "Devil, Elf, Fiend and 1 more need an entry that cannot be found.";
        assert_eq!(
            issues(),
            ["Package not found: Player's Handbook (2024)", lost]
        );
        // Issue #530: one reference into the package that is not loaded names that package (a
        // refused Start says so, never "deleted"); a reference into a loaded package names none.
        let catalogue = Catalogue::load(&modules, None).unwrap();
        let reference = |key: &str| EntryRef {
            id: None,
            key: Some(key.into()),
            link: None,
        };
        assert_eq!(
            catalogue
                .missing_package_of(&reference("phb:spells/wish"))
                .as_deref(),
            Some("Player's Handbook (2024)")
        );
        assert_eq!(
            catalogue.missing_package_of(&reference("book:spells/lost")),
            None
        );
        // With nothing beside the package to name it, the namespace still identifies it.
        fs::remove_dir_all(neighbour).unwrap();
        assert_eq!(issues(), ["Package not found: phb", lost]);
    }

    #[test]
    fn the_campaign_package_is_private_and_listed_with_the_packages() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let package = campaign_package::package_id(id);
        let folder = root.path().join("Campaign Package/Rules");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            root.path().join("Campaign.md"),
            splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: campaign\nsplat_name: Test\nsplat_namespace: test_campaign\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        fs::write(
            root.path().join("Campaign Package/Package.md"),
            splat::content::formats::fixture("Fixture.md", &format!("splat_id: {package}\nsplat_kind: package\nsplat_name: Campaign Package\nsplat_namespace: test_campaign_package\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let rule = Uuid::new_v4();
        fs::write(
            folder.join("Rule.md"),
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {rule}\nsplat_kind: rule\nsplat_name: Rule\nsplat_rule: {{}}\n"
                ),
                "",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        let discovered = CampaignDocument::discover(root.path()).unwrap().unwrap();
        assert_eq!(discovered.id, id);
        let catalogue = Catalogue::load(&[], Some(&discovered)).unwrap();
        assert!(catalogue.errors.is_empty(), "{:?}", catalogue.errors);
        let entry = &catalogue.entries[&rule];
        assert!(entry.private);
        assert_eq!(entry.owner, package);
        assert_eq!(catalogue.package_name(package), "Campaign Package");
    }

    #[test]
    fn a_partial_selection_can_route_to_what_its_entries_require() {
        let root = tempfile::tempdir().unwrap();
        let (campaign_root, folder) = (root.path().join("campaign"), root.path().join("package"));
        fs::create_dir_all(&campaign_root).unwrap();
        fs::create_dir_all(&folder).unwrap();
        let (package, chosen, needed, other) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        fs::write(
            folder.join("Package.md"),
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {package}\nsplat_kind: package\nsplat_name: P\nsplat_namespace: p\n"
                ),
                "",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        let item = |id: Uuid, name: &str, extra: &str| {
            fs::write(
                folder.join(format!("{name}.md")),
                splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: item\nsplat_name: {name}\nsplat_item:\n  category: gear\n{extra}"), "").expect("schema-2 fixture"),
            )
            .unwrap();
        };
        item(
            chosen,
            "Chosen",
            &format!("splat_requires:\n- id: {needed}\n"),
        );
        item(needed, "Needed", "splat_dndbeyond_ids:\n- item:needed\n");
        item(other, "Other", "splat_dndbeyond_ids:\n- item:other\n");
        fs::write(
            campaign_root.join("Campaign.md"),
            splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: campaign\nsplat_name: C\nsplat_namespace: c\nsplat_packages:\n- package:\n    id: {package}\n  selection:\n    mode: selected\n    entries:\n    - id: {chosen}\n", Uuid::new_v4()), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let modules = [Module {
            id: package,
            name: "P".into(),
            path: folder,
        }];
        let destinations = destinations(&campaign_root, &modules);
        assert!(destinations.lists("item:needed"));
        assert!(!destinations.lists("item:other"));
    }
    #[test]
    fn new_work_extends_partial_selections_and_keeps_whole_packages() {
        let (_dir, campaign) = temp_campaign(campaign);
        let package = Uuid::new_v4();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        use_in_campaign(&campaign, package, "Test package", Some(first)).unwrap();
        use_in_campaign(&campaign, package, "Test package", Some(second)).unwrap();
        use_in_campaign(&campaign, package, "Test package", Some(first)).unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        let selection = document
            .selections
            .iter()
            .find(|s| s.package.id == Some(package))
            .unwrap();
        assert_eq!(selection.name.as_deref(), Some("Test package"));
        assert_eq!(
            selection.selection,
            Selection::Selected {
                entries: vec![EntryRef::id(first), EntryRef::id(second)]
            }
        );
        assert!(
            document
                .selections
                .iter()
                .any(|s| s.package.id == Some(builtin_manifest().id))
        );
        use_in_campaign(&campaign, package, "Test package", None).unwrap();
        use_in_campaign(&campaign, package, "Test package", Some(Uuid::new_v4())).unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(
            document
                .selections
                .iter()
                .find(|s| s.package.id == Some(package))
                .unwrap()
                .selection,
            Selection::All
        );
    }
    #[test]
    fn old_package_selections_load_and_missing_names_stay_out_of_identifiers() {
        let id = Uuid::new_v4();
        let old = format!("package: {{id: {id}}}\nselection: {{mode: all}}\n");
        let mut selection: PackageSelection = serde_yaml_ng::from_str(&old).unwrap();
        let message = selection.unavailable_message();
        assert!(message.starts_with("A package that is no longer on this computer."));
        assert!(!message.contains(&id.to_string()));
        selection.name = Some("Ashen Marches".into());
        let text = serde_yaml_ng::to_string(&selection).unwrap();
        assert_eq!(
            serde_yaml_ng::from_str::<PackageSelection>(&text).unwrap(),
            selection
        );
    }

    #[test]
    fn missing_package_counts_campaign_entries_once_not_individual_references() {
        let names = |users: &PackageUsers| -> Vec<String> {
            users.notes.iter().map(|(_, name)| name.clone()).collect()
        };
        let temp = tempfile::tempdir().unwrap();
        let campaign = temp.path();
        let write = |path: &str, text: &str| fs::write(campaign.join(path), text).unwrap();
        let package = Uuid::new_v4();
        let needed = Uuid::new_v4();
        let selection = PackageSelection {
            name: Some("Ashen Marches".into()),
            package: EntryRef::id(package),
            selection: Selection::Selected {
                entries: vec![EntryRef::id(needed)],
            },
        };
        for number in 0..3 {
            let text = note_text(&format!("Entry {number}"), "rule", None);
            let text = patch_fields(
                &text,
                &[(
                    "splat_requires",
                    Some(
                        serde_yaml_ng::to_value(vec![EntryRef::id(needed), EntryRef::id(needed)])
                            .unwrap(),
                    ),
                )],
            )
            .unwrap();
            write(&format!("Entry {number}.md"), &text);
        }
        let files = content::read_folder(campaign).unwrap();
        let catalogue = Catalogue::default();
        assert_eq!(
            selection.unavailable_message(),
            "Splat cannot find Ashen Marches."
        );
        // A package Splat never saw: the entries the selection names by id count, once each,
        // and the answer says it cannot know the rest.
        let users = selection.campaign_users(&catalogue, Some(&files), None);
        assert_eq!((users.notes.len(), users.partial), (3, true));
        assert!(
            catalogue
                .closure(&[selection], Uuid::nil())
                .errors
                .iter()
                .all(|error| !error.contains(&package.to_string()))
        );
        for number in 0..3 {
            fs::remove_file(campaign.join(format!("Entry {number}.md"))).unwrap();
        }

        let twin = |file: &str| {
            let note = note_text("Ambush", "world", None);
            write(file, &format!("{note}\nSee [[{needed}|Wolf]].\n"));
        };
        twin("First.md");
        twin("Second.md");
        let users = PackageSelection {
            name: None,
            package: EntryRef::id(package),
            selection: Selection::Selected {
                entries: vec![EntryRef::id(needed)],
            },
        }
        .campaign_users(
            &catalogue,
            Some(&content::read_folder(campaign).unwrap()),
            None,
        );
        assert_eq!(
            names(&users),
            ["Ambush · First.md", "Ambush · Second.md"],
            "duplicate users keep their paths"
        );
        for path in ["First.md", "Second.md"] {
            fs::remove_file(campaign.join(path)).unwrap();
        }

        // #1117: every link a reader follows uses a package's entry, as a reference field does:
        // by name, by path, an embed, and the links Lookup inserts, by key and by id; in a plain
        // note too. A link the reader hides, or to another name, does not; the entry is not its
        // own user.
        let mut linked = Catalogue::default();
        let wolf_text = patch_fields(
            &note_text("Cinder Wolf", "creature", None),
            &[("splat_key", Some("ashen:creatures/cinder_wolf".into()))],
        )
        .unwrap();
        let wolf = Entry::parse("creatures/Cinder Wolf.md", &wolf_text).unwrap();
        let wolf_id = wolf.id;
        linked.insert(wolf, package, false).unwrap();
        linked.modules.push(ModuleIndex {
            id: package,
            name: "Ashen Marches".into(),
            entries: vec![wolf_id],
            private: false,
        });
        for (name, body) in [
            ("Ambush", "Two [[Cinder Wolf]] wait.".to_owned()),
            ("Den", "![[cinder wolf#Stat block]]".to_owned()),
            ("Path", "See [[creatures/Cinder Wolf|the wolf]].".to_owned()),
            (
                "Pass",
                "[[ashen:creatures/cinder_wolf|Cinder Wolf]] guards it.".to_owned(),
            ),
            ("Ridge", format!("[[{wolf_id}|Cinder Wolf]] howls.")),
            ("Shrine", "A nest of [[Cinder Wolves]].".to_owned()),
            ("Vault", "%% [[Cinder Wolf]] %%".to_owned()),
            // Relative Markdown links, as Lookup's reader follows them (`RelativePath`): from
            // the note's folder, else from the root. A web link, a picture and a path that
            // leaves the campaign do not count.
            (
                "Places/Keep",
                "[The wolf](../creatures/Cinder%20Wolf.md#Bite) waits.".to_owned(),
            ),
            (
                "Gate",
                "[Wolf](<creatures/Cinder Wolf.md>) at the gate.".to_owned(),
            ),
            (
                "Map",
                "[Site](https://example.com/Cinder%20Wolf.md) ![Map](Cinder%20Wolf.png) [Out](../Cinder%20Wolf.md)"
                    .to_owned(),
            ),
        ] {
            fs::create_dir_all(campaign.join(name).parent().unwrap()).unwrap();
            let path = format!("{name}.md");
            let name = name.rsplit('/').next().unwrap();
            write(
                &path,
                &format!("{}\n{body}\n", note_text(name, "world", None)),
            );
        }
        write(
            "Session 3.md",
            "# Session 3\n\nThe party met a [[Cinder Wolf]].\n",
        );
        let files = content::read_folder(campaign).unwrap();
        let whole = PackageSelection::all(Some("Ashen Marches".into()), package);
        let users = whole.campaign_users(&linked, Some(&files), None);
        assert_eq!(
            (names(&users), users.partial),
            (
                [
                    "Ambush",
                    "Den",
                    "Gate",
                    "Keep",
                    "Pass",
                    "Path",
                    "Ridge",
                    "Session 3"
                ]
                .map(str::to_owned)
                .to_vec(),
                false
            ),
            "every link a reader follows counts; a hidden link and another name do not"
        );
        // One outside edit: the next reading reads that file only, and the answer follows it.
        write(
            "Shrine.md",
            &format!(
                "{}\nA nest of [[Cinder Wolf]].\n",
                note_text("Shrine", "world", None)
            ),
        );
        let files = content::read_folder(campaign).unwrap();
        assert_eq!(files.uses_read(), 1, "one changed file is read again");
        let users = whole.campaign_users(&linked, Some(&files), None);
        assert!(names(&users).contains(&"Shrine".to_owned()), "{users:?}");
        assert!(users.unknown.is_empty(), "{users:?}");
        // #1085: a note whose `splat_requires` Splat cannot read may require anything: the
        // answer names its file and is never "nothing". One text reads as a list of one, here
        // the entry's key (#1086).
        let requiring = |name: &str, value: &str| {
            let text = note_text(name, "world", None).replacen(
                "---\n",
                &format!("---\nsplat_requires: {value}\n"),
                1,
            );
            write(&format!("{name}.md"), &text);
        };
        requiring("Ledger", "[12]");
        requiring("Toll", "ashen:creatures/cinder_wolf");
        let files = content::read_folder(campaign).unwrap();
        let users = whole.campaign_users(&linked, Some(&files), None);
        assert!(names(&users).contains(&"Toll".to_owned()), "{users:?}");
        assert_eq!(users.unknown, ["Ledger.md"], "{users:?}");
        // The package is gone: what it held when it was last seen answers, else the words say
        // the answer is partial; never that nothing uses it.
        let known = whole.targets(&linked).unwrap();
        let gone = Catalogue::default();
        assert_eq!(
            whole.campaign_users(&gone, Some(&files), Some(&known)),
            users
        );
        let unknown = whole.campaign_users(&gone, Some(&files), None);
        assert!(unknown.partial && !unknown.none(), "{unknown:?}");
    }
}

/// The campaign where a Library action was taken. A copied folder can have
/// the same campaign ID without owning the original folder's Undo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EntryScope {
    #[default]
    Library,
    Campaign(Uuid, PathBuf),
    /// This write also changed the campaign's package choices.
    Choice(Uuid, PathBuf),
}

impl EntryScope {
    pub fn current(&self, campaigns: &Campaigns) -> bool {
        self.current_in(&ResultScope::new(campaigns))
    }

    pub fn current_in(&self, scope: &ResultScope) -> bool {
        match self {
            Self::Library => scope.active.is_none(),
            Self::Campaign(id, root) | Self::Choice(id, root) => scope.owns(*id, root),
        }
    }
}

/// The notes made by a create or copy, with any choice written to the campaign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    act: FileAct<Option<String>, String>,
    /// The notes' destination. A choice can belong to a different folder.
    root: PathBuf,
    scope: EntryScope,
}

/// A confirmed change ends the ticket. A refusal lets the DM retry.
#[derive(Debug)]
pub enum MadeRefusal {
    Changed(String),
    Retry(String),
}

impl Made {
    pub fn act(&self) -> &FileAct<Option<String>, String> {
        &self.act
    }

    pub fn new(act: FileAct<Option<String>, String>, root: &Path, campaigns: &Campaigns) -> Self {
        let scope = campaigns
            .active_campaign()
            .map_or(EntryScope::Library, |c| EntryScope::Campaign(c.id, c.path));
        Self {
            act,
            root: root.to_owned(),
            scope,
        }
    }

    pub fn undo_linked(&self, root: &Path, path: &str) -> Result<Option<String>, String> {
        let link = note_path(root, path)?;
        writable(Some(root), &link).map_err(|e| e.note_words(path))?;
        self.act
            .undo_with(|_, _| FileAction::UndoLink { root, link: &link })
    }

    pub fn choice(choice: ChoiceWrite) -> Self {
        let (id, root) = choice.campaign;
        Self {
            act: choice.write.into_act(),
            root: root.clone(),
            scope: EntryScope::Choice(id, root),
        }
    }

    pub fn with_choice(mut self, choice: ChoiceWrite) -> Self {
        let choice = Self::choice(choice);
        self.scope = choice.scope;
        self.act.join(choice.act);
        self
    }

    pub fn file(&self) -> Option<&Path> {
        self.act.files().first().map(|file| file.path.as_path())
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.act
            .files()
            .last()?
            .path
            .parent()
            .map(Path::to_path_buf)
    }

    /// A choice is one campaign file, either on its own or joined after the notes.
    fn destinations(&self) -> impl Iterator<Item = (&Path, &str)> {
        let files = self.act.files();
        files.iter().enumerate().map(|(at, file)| {
            let root = match &self.scope {
                EntryScope::Choice(_, campaign) if at + 1 == files.len() => campaign,
                _ => &self.root,
            };
            // An empty relative path fails the same guard as any other invalid destination.
            let relative = file
                .path
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .unwrap_or_default();
            (root.as_path(), relative)
        })
    }

    pub fn paths_changed(&self) -> bool {
        self.destinations()
            .any(|(root, path)| crate::library::note_path_changed(root, path))
    }

    pub fn belongs_to(&self, campaigns: &Campaigns) -> bool {
        self.scope.current(campaigns)
    }

    pub fn scope(&self) -> &EntryScope {
        &self.scope
    }

    /// Takes back what it wrote, as one batch: the notes go and the campaign file gets its exact
    /// bytes back, while each file holds what it wrote; else nothing changes. `Ok(Some(words))`:
    /// done, but a folder was not confirmed. `Err`: why nothing changed, in words.
    pub fn undo(&self, campaigns: &Campaigns) -> Result<Option<String>, MadeRefusal> {
        use MadeRefusal::{Changed, Retry};
        if !self.belongs_to(campaigns) {
            return Err(Retry("The campaign changed. Nothing was undone.".into()));
        }
        // Validate every destination before even the first byte comparison.
        for (root, relative) in self.destinations() {
            crate::library::checked_note_path(root, relative, || {
                format!(
                    "{} is a symbolic link. Restore the folder before Undo.",
                    root.display()
                )
            })
            .map_err(Retry)?;
        }
        if let crate::file_batch::FileState::Changed(path, reason) = self.act.file_state() {
            return Err(Changed(reason.explain(path, FileAction::UndoCreation)));
        }
        if matches!(self.scope, EntryScope::Choice(..)) {
            campaigns.check_choice().map_err(Retry)?;
        }
        self.act
            .undo_with(|_, _| FileAction::UndoCreation)
            .map_err(Retry)
    }
}

/// A campaign choice belongs to the folder where it was written.
#[derive(Clone, Debug)]
pub struct ChoiceWrite {
    campaign: (Uuid, PathBuf),
    write: Wrote,
}

impl ChoiceWrite {
    pub(crate) fn warning(&self) -> Option<&str> {
        self.write.unsynced()
    }
}
