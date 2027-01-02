//! The Library's files: the load of all sources, the paths of notes, and new notes and packages.
use super::*;
use splat_content::file_fault;

/// Add folder and later acts on the copy must agree that this is a package folder.
fn read_package(
    path: &Path,
    conflict: impl FnOnce(&str) -> String,
) -> Result<Arc<content::Folder>, String> {
    let folder = content::read_folder(path)?;
    if let Some(file) = folder.campaigns_in_package(path, None)?.files.first() {
        return Err(conflict(file));
    }
    Ok(folder)
}

pub fn package_without_campaign(path: &Path) -> Result<Arc<content::Folder>, String> {
    read_package(path, |file| {
        format!("Check {file} in the copy. Move the campaign outside the package, then try again.")
    })
}

pub fn local_module(path: &Path) -> Result<Module, String> {
    let path = path.canonicalize().map_err(file_fault::on_read(path))?;
    let folder = read_package(&path, |_| {
        "This folder has a campaign. Choose the folder of one package.".into()
    })?;
    let manifests: Vec<_> = folder
        .entries
        .iter()
        .filter(|e| e.kind == "package")
        .collect();
    let manifest = match &manifests[..] {
        [] => {
            let unread = crate::content_workspace::unread_manifest(&folder, &path);
            let mut faults = crate::content_workspace::folder_faults(&folder);
            let fault = faults.find(|(path, _)| Some(path.as_str()) == unread);
            Err(match fault {
                Some((path, why)) => format!("{path}: {why}"),
                None => {
                    "This folder has no package. Choose a folder with a Package.md file.".into()
                }
            })
        }
        [manifest] => Ok(*manifest),
        more => Err(crate::content_workspace::more_than_one("package", more)),
    }?;
    let namespace = manifest.fields.get("splat_namespace");
    let namespace = namespace
        .and_then(|v| v.as_str())
        .ok_or("The package needs a namespace.")?;
    if !content::resource_key(&format!("{namespace}:library")) || namespace == "dnd2024" {
        return Err(
            "Use a valid package namespace other than the built-in dnd2024 namespace.".into(),
        );
    }
    Ok(Module {
        id: manifest.id,
        name: manifest.name.clone(),
        path,
    })
}

/// The kind that the properties of a note say.
fn saved_kind(kind: &str) -> &str {
    match Section::for_kind(kind) {
        Section::Characters => "rule",
        _ => kind,
    }
}

fn properties(id: Uuid, name: &str, kind: &str, namespace: Option<&str>) -> serde_yaml_ng::Mapping {
    let mut fields = serde_yaml_ng::Mapping::new();
    fields.insert("splat_schema".into(), 2.into());
    fields.insert("splat_id".into(), id.to_string().into());
    fields.insert("splat_kind".into(), saved_kind(kind).into());
    fields.insert("splat_name".into(), name.into());
    match (namespace, kind) {
        (Some(namespace), _) => drop(fields.insert("splat_namespace".into(), namespace.into())),
        (None, "world") => drop(fields.insert("splat_type".into(), "other".into())),
        (None, "campaign") => {}
        (None, _) if saved_kind(kind) != kind => {
            let category = [("category".into(), kind.into())];
            let rule = serde_yaml_ng::Mapping::from_iter(category);
            fields.insert("splat_rule".into(), rule.into());
        }
        (None, _) => {
            let empty = serde_yaml_ng::Value::Mapping(serde_yaml_ng::Mapping::new());
            let own = content::required_field(kind).map(str::to_owned);
            fields.insert(own.unwrap_or_else(|| format!("splat_{kind}")).into(), empty);
        }
    }
    fields
}

/// What Splat can do for a note that lost lines of its properties.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// Nothing: the DM repairs the note.
    Nothing,
    /// The DM says first if this item with contents is a container.
    Kind,
    /// Splat can write the lines again.
    Lines,
}

/// The note with the property lines that it lost, or what it needs first. Every line that is there stays as it is. The
/// properties say the kind: `splat_kind`, or one such as `splat_spell`. Its folder says the rest.
/// Nothing comes back when a line is wrong, when nothing says the kind, or when the two disagree.
fn completed(path: &str, text: &str, id: Uuid) -> Result<String, Lost> {
    let (note, clear) = with_lines(path, text, id).ok_or(Lost::Nothing)?;
    clear.then_some(note).ok_or(Lost::Kind)
}

/// The completed note, and if its kind is clear.
fn with_lines(path: &str, text: &str, id: Uuid) -> Option<(String, bool)> {
    let text = splat_content::normalise_line_endings(text.trim_start_matches('\u{feff}'));
    let words = text.trim_start();
    let words = words.strip_prefix("---\n").unwrap_or(words);
    let (front, body) = words.split_once("\n---\n")?;
    let fields: serde_yaml_ng::Mapping = serde_yaml_ng::from_str(front).ok()?;
    let said = fields.get("splat_kind").and_then(|kind| kind.as_str());
    let of_field = |key: &serde_yaml_ng::Value| content::kind_of_field(key.as_str()?);
    let says: Vec<_> = match said {
        Some(kind) => vec![kind],
        None => fields.keys().filter_map(of_field).collect(),
    };
    let kinds = || content::dm_words::NEW_KINDS.iter().map(|(kind, ..)| *kind);
    let in_folder = |kind: &&str| {
        let mut folders = path.split('/').rev().skip(1);
        folders.any(|folder| folder == kind_folder(kind))
    };
    let mut by_folder = kinds().filter(in_folder);
    let by_folder = by_folder.find(|kind| says.is_empty() || says.contains(&saved_kind(kind)));
    let other_folder = by_folder.is_none() && kinds().any(|kind| in_folder(&kind));
    // Only a World note has a `splat_type`.
    if said.is_none() && (other_folder || fields.contains_key("splat_type")) {
        return None;
    }
    let mut said_kinds = kinds().chain(["container"]);
    let kind = by_folder.or_else(|| said_kinds.find(|kind| says == [*kind]))?;
    let heading = body.lines().find_map(|line| line.strip_prefix("# "));
    let name = heading.map(str::trim).filter(|name| !name.is_empty());
    let name = name.or(Path::new(path).file_stem()?.to_str())?;
    let mut lost = properties(id, name, kind, None);
    let written = content::stat_blocks::roots(kind);
    lost.retain(|key, _| {
        let in_table = key.as_str().is_some_and(|key| written.contains(&key));
        !in_table && !fields.contains_key(key)
    });
    // A rule can be a feat or a species: only its folder says so.
    if by_folder.is_none() && lost.contains_key("splat_rule") {
        return None;
    }
    let lost = match lost.is_empty() {
        true => String::new(),
        false => splat::content::yaml::words(&lost).ok()?,
    };
    let note = format!("---\n{lost}{words}");
    let made = Entry::parse(path, &note).ok()?;
    // An item with contents can be a container: the DM says which.
    let unclear = said.is_none() && kind == "item" && !made.inventory.is_empty();
    Some((note, !unclear))
}

/// The note with the property lines that it lost, and if its id is a new one.
pub fn with_lost_lines(path: &str, text: &str) -> Option<(String, bool)> {
    let id = crate::hermetic::new_uuid();
    let note = completed(path, text, id).ok()?;
    let new = crate::content_workspace::note_id(&note) == Some(id);
    Some((note, new))
}

pub fn lost_lines(path: &str, text: &str) -> Lost {
    match completed(path, text, Uuid::from_u128(1)) {
        Ok(_) => Lost::Lines,
        Err(lost) => lost,
    }
}

/// The text of a new note of a kind. `namespace` is for a package.
pub fn note_text(name: &str, kind: &str, namespace: Option<&str>) -> String {
    let mut fields = properties(crate::hermetic::new_uuid(), name, kind, namespace);
    let starter = match kind {
        "creature" => {
            "splat_creature: {size: medium, type: humanoid, alignment: Neutral, movement_text: 30 ft., cr_text: '1 (XP 200; PB +2)'}
splat_stats: {initiative: {value: 0}, speed: {value: 30, unit: ft}, strength: {value: 10}, dexterity: {value: 10}, constitution: {value: 10}, intelligence: {value: 10}, wisdom: {value: 10}, charisma: {value: 10}}"
        }
        "spell" => {
            "splat_spell: {level: 1, school: evocation, casting_time: Action, range_text: 60 feet, components: [verbal, somatic], duration: Instantaneous}"
        }
        "item" => "splat_item: {category: wondrous_item, rarity: common, equipment: {attunement: none}}",
        _ => "{}",
    };
    let starter: serde_yaml_ng::Mapping = serde_yaml_ng::from_str(starter).expect("starter fields");
    let mut table = String::new();
    if !starter.is_empty() {
        fields.extend(starter);
        table = content::stat_blocks::render(&fields, kind).expect("starter stats");
        for key in content::stat_blocks::roots(kind) {
            fields.remove(*key);
        }
    }
    let body = match kind {
        "creature" => "## Traits\n\n## Actions\n\n",
        "spell" => "## Description\n\nDescribe the spell.\n",
        "item" => "Describe the item and its use.\n",
        "campaign" => "## Packages\n\n## Rule choices\n\n| Rule | Choice |\n| --- | --- |\n",
        "effect" => "Describe what changes and when it ends.\n",
        "rule" => "Describe when and how this rule applies.\n",
        "feat" => "Prerequisite: none\n\nDescribe what the character gets.\n",
        "species" => {
            "Creature Type: Humanoid\\\nSize: Medium\\\nSpeed: 30 feet\n\nDescribe the traits.\n"
        }
        "background" => {
            "Ability Scores: \\\nFeat: \\\nSkill Proficiencies: \\\nTool Proficiency: \\\nEquipment: \n"
        }
        "class_feature" => "Class and level: \n\nDescribe what the character gets.\n",
        "rule_group" => "## Rules\n\nDescribe the rules this group enables.\n",
        _ => "",
    };
    let yaml = splat::content::yaml::words(&fields).expect("string fields");
    format!("---\n{yaml}---\n\n# {name}\n\n{table}{body}")
}

/// The folder of a new note of a kind. A kind that the DM cannot choose for one can have none.
pub fn kind_folder(kind: &str) -> &'static str {
    match Section::for_kind(kind) {
        Section::Creatures => "Creatures",
        Section::Spells => "Spells",
        Section::Items => "Items",
        Section::Rules if kind == "effect" => "Effects",
        Section::Rules | Section::Glossary => "Rules",
        Section::Characters => match kind {
            "feat" => "Feats",
            "species" => "Species",
            "background" => "Backgrounds",
            "class_feature" => "Class features",
            _ => "",
        },
        _ => "",
    }
}

/// The folder of a copy: the one where a new note of its kind goes.
pub fn copy_folder(entry: &Entry) -> &'static str {
    kind_folder(presentation::category(entry))
}

/// The folders under `root`, and the usual one of the new note.
pub fn folder_choices(root: &Path, usual: &str) -> Vec<String> {
    fn visit(root: &Path, path: &Path, folders: &mut BTreeSet<String>) {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if folder && !entry.file_name().to_string_lossy().starts_with('.') {
                let path = entry.path();
                let inside = path.strip_prefix(root).unwrap_or(&path);
                folders.insert(inside.to_string_lossy().into_owned());
                visit(root, &path, folders);
            }
        }
    }
    let usual = Some(usual).filter(|usual| !usual.is_empty());
    let mut folders: BTreeSet<_> = usual.map(str::to_owned).into_iter().collect();
    visit(root, root, &mut folders);
    folders.into_iter().collect()
}

pub fn package_path_problem(path: &Path, name: &str, namespace: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("Type a name first.")
    } else if namespace == "dnd2024" {
        Some("Dnd2024 is reserved. Choose another package name.")
    } else if !content::resource_key(&format!("{namespace}:library")) {
        Some("Choose a package name with letters and numbers, such as My Homebrew.")
    } else if !path.is_absolute() {
        Some("Enter an absolute path for the parent folder.")
    } else {
        None
    }
}

impl Campaigns {
    /// Make a package folder and register it. The second answer says why the open campaign did
    /// not choose it.
    pub fn create_package(
        &mut self,
        path: &Path,
        name: &str,
        namespace: &str,
        choose: bool,
    ) -> Result<(Module, Option<String>), String> {
        self.check_package(path, Some(namespace))?;
        let campaign = self.active_id().filter(|_| choose);
        let parent = path.parent().ok_or("Choose a parent folder.")?;
        fs::create_dir_all(parent).map_err(file_fault::on_make_folder(parent))?;
        let module = create_module(path, name, namespace)?;
        self.register_module(module.clone()).map_err(|reason| format!(
            "Created {}, but could not add it to your packages. {reason} Then choose Add folder.",
            path.display()
        ))?;
        let choice = campaign.map(|id| self.choose_in_campaign(id, module.id, None));
        Ok((module, choice.and_then(Result::err)))
    }
}

pub fn create_module(path: &Path, name: &str, namespace: &str) -> Result<Module, String> {
    fs::create_dir(path).map_err(file_fault::on_make_folder(path))?;
    let text = note_text(name.trim(), "package", Some(namespace));
    #[allow(
        clippy::disallowed_methods,
        reason = "create the manifest of a new package"
    )]
    crate::file_act::save_entry(path, "Package.md", None, &text).inspect_err(|_| {
        let _ = fs::remove_dir(path);
    })?;
    local_module(path)
}

pub(crate) fn note_path_rule(relative: &str) -> Option<&'static str> {
    let mut parts = Path::new(relative).components();
    let normal = parts.all(|part| matches!(part, std::path::Component::Normal(_)));
    (relative.is_empty() || !normal).then_some("Use a relative note path within the package.")
}

/// The campaign of a cached path can change before the Library loads again.
/// Check it when using the file, including when the words have not changed.
pub struct CheckedFile<'a> {
    root: &'a Path,
    relative: &'a str,
}

impl OwnerKey {
    pub(crate) fn campaign_id(self) -> Option<Uuid> {
        match self {
            Self::Campaign(id) => Some(id),
            Self::Package(_) | Self::Builtin => None,
        }
    }
}

impl Module {
    /// The registration names the expected package even after sync reuses its folder.
    pub(crate) fn check_manifest(&self, manifest: &Entry) -> Result<(), String> {
        if manifest.id != self.id {
            let why = crate::content_workspace::OTHER_ID;
            return Err(format!(
                "{} {why}. It belongs to “{}”. Restore the folder of “{}” and try again.",
                self.path.join(&manifest.path).display(),
                manifest.name,
                self.name
            ));
        }
        Ok(())
    }

    pub fn check_identity(&self) -> Result<(), String> {
        let file = content::package_names::current_manifest(&self.path)
            .map_err(|why| format!("{} for “{}”.", why, self.name))?
            .ok_or_else(|| format!("Repair Package.md for “{}” in Library first.", self.name))?;
        self.check_manifest(&file)
    }

    /// Entries still belong to the registered folder while its manifest is
    /// missing, damaged or duplicated. Only a readable replacement changes that.
    pub(crate) fn check_entry_owner(&self) -> Result<(), String> {
        // The usual case needs just the registered file, even in a large library.
        if let Ok(text) = fs::read_to_string(self.path.join("Package.md"))
            && let Ok(entry) = Entry::parse("Package.md", &text)
            && entry.kind == "package"
            && entry.id == self.id
        {
            return Ok(());
        }
        // A renamed manifest can be anywhere in the folder.
        let folder = package_folder(self)?;
        match self.replacement(&folder) {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }

    pub(crate) fn manifest_in<'a>(&self, entries: &'a [Entry]) -> Option<&'a Entry> {
        entries
            .iter()
            .filter(|entry| entry.kind == "package")
            .min_by_key(|entry| (entry.id != self.id, entry.path != "Package.md"))
    }

    pub(crate) fn replacement(&self, folder: &content::Folder) -> Option<String> {
        self.check_manifest(self.manifest_in(&folder.entries)?)
            .err()
    }
}

impl Owner {
    pub fn checked_file<'a>(&'a self, relative: &'a str) -> Result<CheckedFile<'a>, String> {
        let root = self.root().ok_or("Built-in entries have no file.")?;
        let file = CheckedFile::new(root, self.key().campaign_id(), relative)?;
        if let Self::Package(module) = self {
            module.check_entry_owner()?;
        }
        Ok(file)
    }

    pub fn check_files(&self, files: &[PathBuf]) -> Result<(), String> {
        let Some(root) = self.root() else {
            return Ok(());
        };
        let mut paths = files
            .iter()
            .filter_map(|path| path.strip_prefix(root).ok())
            .peekable();
        if paths.peek().is_none() {
            return Ok(());
        }
        content::check_file_owners(root, self.key().campaign_id(), paths)?;
        if let Self::Package(module) = self {
            module.check_entry_owner()?;
        }
        Ok(())
    }
}

impl Note {
    /// A manifest may have disappeared or become unreadable since editing began.
    /// Check the destination before comparing the draft with what is there now.
    pub fn checked_file(&self) -> Result<CheckedFile<'_>, String> {
        if let Owner::Package(module) = &self.owner
            && self.is_manifest()
        {
            let folder = content::read_folder(&module.path)?;
            // A changed baseline must still reach the comparison. A creation
            // cannot replace any bytes, even before the comparison opens.
            if !self.manifest_gone() || !module.path.join(&self.path).exists() {
                module.check_manifest_path(&folder, &self.path, self.entry.as_ref())?;
            } else if let Some(why) = module.replacement(&folder) {
                return Err(why);
            }
            return CheckedFile::new(&module.path, None, &self.path);
        }
        self.owner.checked_file(&self.path)
    }
}

impl<'a> CheckedFile<'a> {
    pub(crate) fn new(
        root: &'a Path,
        campaign: Option<Uuid>,
        relative: &'a str,
    ) -> Result<Self, String> {
        // A folder typed in New entry must stay inside its owner before we list it.
        if let Some(rule) = note_path_rule(relative) {
            return Err(rule.into());
        }
        match campaign {
            Some(id) => content::check_campaign_note(root, id, relative)?,
            None => content::check_package_note(root, relative)?,
        }
        Ok(Self { root, relative })
    }

    /// The text of the file now, or nothing when it is gone.
    pub fn read(&self) -> Result<Option<String>, FileFault> {
        let Ok(path) = note_path(self.root, self.relative) else {
            return Ok(None);
        };
        file_fault::if_there(fs::read_to_string(path))
            .map_err(|error| FileFault::read(self.relative, &error))
    }
}

pub fn note_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let link = |path: &Path| fs::symlink_metadata(path).map(|meta| meta.file_type().is_symlink());
    if link(root).map_err(|error| FileFault::read(root, &error).message())? {
        return Err("The folder is now a symbolic link. Add the folder that it leads to.".into());
    }
    if let Some(rule) = note_path_rule(relative) {
        return Err(rule.into());
    }
    let mut path = root.to_path_buf();
    for part in Path::new(relative).components() {
        path.push(part);
        if link(&path).unwrap_or(false) {
            return Err("Editing through symbolic links is not supported.".into());
        }
    }
    Ok(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    File,
    Folder,
}

impl ReadOnly {
    pub fn of(root: &Path, path: &Path) -> Option<Self> {
        let locked = |path| fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly());
        locked(path)
            .then_some(Self::File)
            .or_else(|| locked(root).then_some(Self::Folder))
    }

    pub fn draft_warning(self) -> &'static str {
        match self {
            Self::File => "This file is read only. Changes stay in your local draft.",
            Self::Folder => "The campaign folder is read only. Changes stay in your local draft.",
        }
    }

    fn cause(self) -> &'static str {
        match self {
            Self::File => "This file is read only. Make it writable, then",
            Self::Folder => "The folder of this file is read only. Make it writable, then",
        }
    }

    pub fn reason(self) -> String {
        format!("{} try again.", self.cause())
    }

    pub fn delete_reason(self) -> String {
        format!("{} delete it again.", self.cause())
    }
}

fn loaded_text(root: &Path, folder: &content::Folder, path: &str) -> Result<SharedText, String> {
    let full = note_path(root, path)?;
    match folder.shared_text(path) {
        Some(text) => Ok(text.into()),
        None => fs::read_to_string(full)
            .map(SharedText::from)
            .map_err(|error| FileFault::read(path, &error).message()),
    }
}

fn problem_note(
    root: &Path,
    folder: &content::Folder,
    error: content::Diagnostic,
    owner: Owner,
) -> Result<Note, String> {
    let full = note_path(root, &error.path)?;
    let read = match folder.shared_text(&error.path) {
        Some(text) => Ok(text.into()),
        None if full.is_dir() => fs::read_dir(&full).map(|_| SharedText::default()),
        None => fs::read_to_string(&full).map(SharedText::from),
    };
    let fault = read
        .as_ref()
        .err()
        .map(|cause| FileFault::read(&error.path, cause));
    let cause = fault.as_ref().map(|fault| fault.cause().to_owned());
    Ok(Note {
        error: Some(cause.unwrap_or(error.message)),
        path: error.path,
        text: read.unwrap_or_default(),
        fault,
        owner,
        ..Note::default()
    })
}

fn package_folder(module: &Module) -> Result<std::sync::Arc<content::Folder>, String> {
    let path = module.path.canonicalize();
    content::read_folder(&path.map_err(file_fault::on_read(&module.path))?)
}

fn package_notes(module: &Module, folder: &content::Folder) -> Result<Vec<Note>, String> {
    let owner = Owner::Package(module.clone());
    let mut notes = Vec::new();
    let path = crate::content_workspace::manifest_path_in(folder, module);
    if let Some(message) = module.replacement(folder) {
        let error = content::Diagnostic { path, message };
        let mut note = problem_note(&module.path, folder, error, owner)?;
        note.manifest_path = ManifestPath::Occupied;
        return Ok(vec![note]);
    }
    let mut errors = folder.errors.clone();
    if !folder.entries.iter().any(|entry| entry.kind == "package") {
        if !module.path.join(&path).exists() {
            notes.push(Note {
                path,
                error: Some(crate::content_workspace::DELETED_MANIFEST.into()),
                manifest_path: ManifestPath::Missing,
                owner: owner.clone(),
                ..Note::default()
            });
        } else if folder.note(&path).is_none()
            && let Some(message) = crate::content_workspace::occupied_manifest(folder, &path)
        {
            let error = content::Diagnostic { path, message };
            let mut note = problem_note(&module.path, folder, error, owner.clone())?;
            note.manifest_path = ManifestPath::Occupied;
            notes.push(note);
        } else if errors.iter().all(|error| error.path != path)
            && let Err(message) =
                loaded_text(&module.path, folder, &path).and_then(|text| Entry::parse(&path, &text))
        {
            errors.push(content::Diagnostic { path, message });
        }
    }
    let own = folder
        .entries
        .iter()
        .find(|e| e.kind == "package" && e.id == module.id);
    for entry in &folder.entries {
        let text = loaded_text(&module.path, folder, &entry.path)?;
        let mut note = Note::from_entry(entry.clone(), text, owner.clone());
        if entry.kind == "package"
            && entry.id != module.id
            && let Some(own) = own
        {
            note.entry = None;
            note.manifest_path = ManifestPath::Occupied;
            note.error = Some(format!(
                "This is a second package file. Splat uses {}. Move this one out of the folder.",
                own.path
            ));
        }
        notes.push(note);
    }
    for error in errors {
        notes.push(problem_note(&module.path, folder, error, owner.clone())?);
    }
    Ok(notes)
}

fn campaign_notes(
    campaign: &Campaign,
    folder: &content::Folder,
    repair: Option<&content::Diagnostic>,
) -> Result<Vec<Note>, String> {
    let owner = Owner::Campaign(campaign.clone());
    let mut notes = Vec::new();
    for entry in folder.entries.iter().filter(|entry| {
        entry.kind != "campaign" && !splat::character::campaign_package::is_manifest(entry)
    }) {
        let text = loaded_text(&campaign.path, folder, &entry.path)?;
        notes.push(Note::from_entry(entry.clone(), text, owner.clone()));
    }
    // Bad settings can stop a campaign file that parsed. List its source for
    // repair, without repeating files the parser already found.
    let repair = repair.filter(|fault| folder.errors.iter().all(|e| e.path != fault.path));
    for error in folder.errors.iter().chain(repair).cloned() {
        notes.push(problem_note(&campaign.path, folder, error, owner.clone())?);
    }
    Ok(notes)
}

fn builtin_notes() -> Result<Vec<Note>, String> {
    let entries = content::definitions::entries()?.iter().cloned();
    let note = |entry: Entry| {
        let text = content::definitions::source_file(&entry.path).ok_or("Missing built-in note")?;
        Ok(Note::from_entry(
            entry,
            SharedText::embedded(text),
            Owner::Builtin,
        ))
    };
    entries.map(note).collect()
}

/// Read all sources. A package or a campaign that cannot be read stops only itself.
pub fn load_all(modules: &[Module], campaign: Option<&Campaign>) -> Result<Loaded, String> {
    let mut notes = builtin_notes()?;
    let mut load_errors = Vec::new();
    let mut campaign_repair = None;
    let mut folders = Vec::with_capacity(modules.len() + 1);
    let (mut whole, mut chosen, mut uses) = Default::default();
    let mut key = None;
    // The catalogue records a folder error, but cannot confirm a failure
    // to read notes from a folder that opened. Pictures are separate.
    let mut notes_match_folders = true;
    let named = modules.iter().map(|module| (&*module.name, &*module.path));
    for (module, name) in modules.iter().zip(crate::campaigns::folder_labels(named)) {
        let art = splat::content::art::ArtIndex::default().add_package(&module.path);
        load_errors.extend(art.err().map(|error| format!("{name}: {error}")));
        let read = package_folder(module);
        match read.clone().and_then(|folder| {
            package_notes(module, &folder).inspect_err(|_| notes_match_folders = false)
        }) {
            Ok(found) => notes.extend(found),
            Err(error) => load_errors.push(format!("{name}: {error}")),
        }
        folders.push(read);
    }
    if let Some(campaign) = campaign {
        let choices = campaign.read_folder().and_then(|folder| {
            let document = CampaignDocument::read_in(campaign, &folder);
            let repair = document.as_ref().err().and_then(|error| error.repair());
            notes.extend(campaign_notes(campaign, &folder, repair)?);
            campaign_repair =
                repair.map(|error| (OwnerKey::Campaign(campaign.id), error.path.clone()));
            let document = document?;
            folders.push(Ok(folder));
            let catalogue = Catalogue::from_folders(modules, Some(campaign), folders)?;
            key = Some(catalogue.source());
            let closure = catalogue.closure(&document.selections, campaign.id);
            whole = document.whole_packages(&catalogue);
            Ok(closure)
        });
        match choices {
            Ok(closure) => {
                let direct: HashSet<Uuid> = closure.direct.iter().copied().collect();
                uses = Some(
                    closure
                        .required
                        .keys()
                        .copied()
                        .chain(direct.clone())
                        .collect(),
                );
                chosen = Some(direct);
            }
            Err(_) if campaign_repair.is_some() => {}
            Err(error) => load_errors.push(format!("{}: {error}", campaign.name)),
        }
    } else {
        key = Some(CatalogueSource::packages(modules, &folders));
    }
    notes.sort_by_cached_key(|note| natural_key(note.name()));
    let packages = modules.iter().cloned().map(Owner::Package);
    let mut all = Loaded {
        catalogue: key.filter(|_| notes_match_folders),
        owners: packages
            .chain(campaign.cloned().map(Owner::Campaign))
            .collect(),
        whole,
        chosen,
        uses,
        campaign_repair,
        load_errors,
        ..Loaded::new(notes)
    };
    all.problems = std::thread::scope(|scope| {
        let problems = scope.spawn(|| all.check_all());
        let _ = all.index();
        problems.join().unwrap_or_default()
    });
    Ok(all)
}

/// What a load was made of. Another key needs another load.
pub struct LoadKey {
    campaign: OpenAt,
    packages: Vec<(Uuid, PathBuf)>,
}

impl LoadKey {
    pub fn new(campaigns: &Campaigns) -> Self {
        let packages = campaigns.modules().iter().map(|m| (m.id, m.path.clone()));
        Self {
            campaign: campaigns.open_at(),
            packages: packages.collect(),
        }
    }

    pub fn campaign(&self) -> Option<Uuid> {
        self.campaign.as_ref().map(|(id, _)| *id)
    }

    pub fn matches(&self, campaigns: &Campaigns) -> bool {
        let active = campaigns.active_id().and_then(|id| campaigns.campaign(id));
        let own = self
            .campaign
            .as_ref()
            .map(|(id, path)| (*id, path.as_path()));
        let packages = self.packages.iter().map(|(id, path)| (*id, path));
        own == active.map(Campaign::place)
            && packages.eq(campaigns.modules().iter().map(|m| (m.id, &m.path)))
    }
}

pub struct CatalogueSubtitle {
    pub words: String,
    /// The part to keep on a narrow row when the name alone is ambiguous.
    pub distinction: Option<String>,
}

pub fn catalogue_subtitles(catalogue: &Catalogue) -> HashMap<Uuid, CatalogueSubtitle> {
    let entries = catalogue.entries.values().map(|found| found.entry.clone());
    let notes = entries.map(|entry| Note::from_entry(entry, String::new(), Owner::Builtin));
    let loaded = Loaded::new(notes.collect());
    let mut labels = HashMap::new();
    let mut names = HashMap::new();
    let mut details = HashMap::new();
    for (at, note) in loaded.notes.iter().enumerate() {
        let Some(entry) = &note.entry else { continue };
        let line = loaded.subtitle_line(at, None);
        let words = line.whole();
        if line.shared && catalogue.selectable(entry.id) {
            let name = (catalogue.entries[&entry.id].owner, &entry.name);
            let heading = line.source.trim_start_matches([' ', '›', '·']);
            let short = if heading.is_empty() { &words } else { heading };
            *names.entry(name).or_insert(0) += 1;
            details
                .entry((name, short.to_owned()))
                .or_insert_with(Vec::new)
                .push((entry.id, at));
        }
        labels.insert(
            entry.id,
            CatalogueSubtitle {
                words,
                distinction: None,
            },
        );
    }
    for ((name, short), ids) in details {
        if names[&name] == 1 {
            continue;
        }
        if let [(id, _)] = ids.as_slice() {
            labels.get_mut(id).unwrap().distinction = Some(short);
            continue;
        }
        // The Library already found the shortest folder or file for each twin.
        let same = loaded.same_name(name.1);
        for (id, at) in ids {
            let end = &same.ends[&at];
            let label = labels.get_mut(&id).unwrap();
            label.words += &format!(" · {end}");
            label.distinction = Some(end.to_string());
        }
    }
    labels
}

/// Sort `Wolf 10` after `Wolf 9`.
pub fn natural_key(name: &str) -> Vec<(String, u64)> {
    let lower = name.to_lowercase();
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(digit) = c.to_digit(10) else {
            text.push(c);
            continue;
        };
        let mut number = u64::from(digit);
        while let Some(digit) = chars.peek().and_then(|c| c.to_digit(10)) {
            number = number.saturating_mul(10).saturating_add(u64::from(digit));
            chars.next();
        }
        parts.push((std::mem::take(&mut text), number));
    }
    parts.push((text, 0));
    parts
}
