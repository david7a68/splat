//! The form of a new entry, and the form of the packages.
use super::{entry::ARMOR_CLASS, *};
use crate::content_workspace::{
    CampaignDocument, ChoiceWrite, ContentEdits, EntryUse, OpenAt, PackageCopy,
};
use splat_content_ui::file_act::save_entry;
use std::{cell::RefCell, rc::Rc};

pub(super) const NO_NAME: &str = "Type a name first.";
const NEW_ENTRY: &str = "new entry";
const NEW_PACKAGE: &str = "new package";
const NOT_LOADED: &str = "Splat could not read the Library. Press Try again.";

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NewEntry {
    pub name: String,
    pub kind: String,
    pub folder: String,
    pub folder_changed: bool,
    pub destination: Option<OwnerKey>,
    pub not_used: bool,
}

impl NewEntry {
    pub fn shown_name(&self) -> &str {
        match self.name.trim() {
            "" => "New entry",
            name => name,
        }
    }

    pub fn dismiss_label(&self) -> String {
        match self.changed() {
            true => format!("Discard “{}”", self.shown_name()),
            false => "Cancel".into(),
        }
    }

    pub fn changed(&self) -> bool {
        !self.name.is_empty() || (!self.folder.is_empty() && self.folder_changed)
    }

    pub fn set_kind(&mut self, kind: &str) {
        if !self.folder_changed {
            self.folder = kind_folder(kind).into();
        }
        self.kind = kind.to_owned();
    }

    pub fn set_folder(&mut self, words: &str) {
        self.folder = words.to_owned();
        self.folder_changed = true;
    }

    fn file_name(&self) -> String {
        format!("{}.md", self.name.trim())
    }

    pub fn path(&self) -> String {
        let file = self.file_name();
        match self.folder.trim().trim_end_matches('/') {
            "" => file,
            folder => format!("{folder}/{file}"),
        }
    }
}

impl Packages {
    /// The name that the DM typed, else the folder.
    pub fn shown_name(&self) -> &str {
        let names = [self.creation.name.trim(), self.path.trim()];
        let typed = names.into_iter().find(|name| !name.is_empty());
        typed.unwrap_or("New package")
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Packages {
    /// The folder to add.
    pub path: String,
    /// Why Splat cannot add this folder.
    #[serde(skip)]
    pub refused: Option<String>,
    #[serde(flatten)]
    pub creation: NewPackage,
    /// The folder to add is a copy of this registered package.
    pub copy: Option<Module>,
    /// While the folder is being retyped, remember whose name is in the field.
    /// Only a fresh read can put a package back in `copy` for registration.
    #[serde(skip)]
    previous_copy: Option<Module>,
    /// The saved form already belongs to this campaign through its draft.
    #[serde(skip)]
    pub(super) copy_campaign: Option<Uuid>,
    /// Keep the folder's claims while the form waits for a retry.
    #[serde(skip)]
    _reader: Option<content::CampaignReader>,
    pub copy_name: String,
    pub naming: bool,
    pub copy_not_used: bool,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct NewPackage {
    pub name: String,
    pub folder: Option<PathBuf>,
    pub not_used: bool,
}

impl NewPackage {
    pub fn changed(&self) -> bool {
        !self.name.is_empty() || self.folder.is_some() || self.not_used
    }

    fn namespace(&self) -> String {
        let name = self.name.trim().to_lowercase();
        let safe = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
        name.chars().map(safe).collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum PackageFocus {
    Folder,
    Name,
}

/// The names as they were when the package left Splat. Reloading the Library loses the
/// connection to the missing creatures, including those in unsaved rosters.
pub struct PackageRemoval {
    pub id: design::ResultOrder,
    pub label: String,
    pub names: [Vec<String>; 3],
}

fn package_object(id: Uuid) -> String {
    format!("package {id}")
}

fn roster_object(id: Uuid) -> String {
    format!("rosters {id}")
}

/// The notes that Splat could not point at a copy.
fn unread_object(id: Uuid) -> String {
    format!("unread rosters {id}")
}

/// A registered copy, and what the open campaign does with it.
struct Copied {
    copy: PackageCopy,
    campaign: OpenAt,
    choice: Option<ChoiceWrite>,
    /// The encounters and groups that use the copy in place of the original.
    rosters: RefCell<Option<ContentEdits>>,
}

impl Copied {
    fn check(&self, campaigns: &Campaigns) -> Result<(), String> {
        campaigns.still_open(&self.campaign)?;
        let module = &self.copy.module;
        campaigns.still_registered(module.id, Some(module))?;
        module.check_identity()
    }
}

/// The campaigns that chose the package, by its id or by a name that no other package has.
fn campaigns_that_choose(package: &Module, campaigns: &Campaigns) -> Vec<(Uuid, String)> {
    let names = campaigns.package_names();
    let documents = campaigns.labeled_campaigns();
    let documents = documents.filter_map(|(campaign, label)| {
        let document = CampaignDocument::load(campaign).ok()?;
        let mut choices = document.choices(&names).into_iter();
        let chosen = choices.any(|choice| choice.package.id == Some(package.id));
        chosen.then_some((campaign.id, label))
    });
    documents.collect()
}

impl Library {
    pub fn entry_draft(&self) -> bool {
        self.new_entry.changed()
    }

    pub fn package_draft(&self) -> bool {
        !self.package.path.is_empty() || self.package.creation.changed()
    }

    /// The DM opens a form. An entry that waits for a load does not open over it.
    fn show_form(&mut self, form: Form) {
        self.wanted = None;
        self.form = form;
    }

    pub fn open_new_entry(&mut self) {
        self.use_reader();
        if self.form != Form::Entry && !self.new_entry.changed() {
            self.new_entry.set_kind(self.view.section.new_kind());
        }
        self.show_form(Form::Entry);
        self.focus_new_name = true;
    }

    /// Put the form away. A changed form stays as a draft.
    pub fn hide_new_entry(&mut self) {
        self.form = Form::Closed;
        if !self.new_entry.changed() {
            self.new_entry = NewEntry::default();
        }
    }

    pub fn edit_new_entry(&mut self, edit: impl FnOnce(&mut NewEntry)) {
        edit(&mut self.new_entry);
        self.form_changed(NEW_ENTRY);
    }

    /// The last refusal and the discard of the form were for its old words.
    fn form_changed(&mut self, form: &str) {
        self.acts.changed(form);
        self.acts.take_refusal();
    }

    /// The folder that gets the new entry: the chosen one, or else the one that the page shows.
    pub fn new_owner(&self, campaigns: &Campaigns) -> Option<Owner> {
        let campaign = campaigns.active_campaign();
        let package = |id| campaigns.registered_module(id).cloned().map(Owner::Package);
        match (self.new_entry.destination, self.view.scope) {
            (Some(OwnerKey::Campaign(id)), _) => {
                campaign.filter(|open| open.id == id).map(Owner::Campaign)
            }
            (Some(OwnerKey::Package(id)), _) => package(id),
            (Some(OwnerKey::Builtin), _) => None,
            (None, Scope::Package(id)) if package(id).is_some() => package(id),
            (None, _) => campaign
                .map(Owner::Campaign)
                .or_else(|| campaigns.modules().first().cloned().map(Owner::Package)),
        }
    }

    pub fn new_places(campaigns: &Campaigns) -> Vec<(OwnerKey, String)> {
        let campaign = campaigns.active_id().into_iter();
        let campaign = campaign.map(|id| (OwnerKey::Campaign(id), "Campaign".to_owned()));
        let packages = campaigns.labeled_packages();
        campaign
            .chain(packages.map(|(package, label)| {
                (OwnerKey::Package(package.id), format!("Package · {label}"))
            }))
            .collect()
    }

    /// The campaign uses each entry of this package.
    pub fn whole_package(&self, owner: Option<&Owner>) -> bool {
        let package = owner.and_then(Owner::package_id);
        let loaded = package.zip(self.loaded.as_ref());
        loaded.is_some_and(|(id, loaded)| loaded.whole.contains(&id))
    }

    /// Why New entry waits.
    pub fn new_entry_blocked(&self, campaigns: &Campaigns) -> Option<&'static str> {
        let failed = self.loaded.is_none().then_some(NOT_LOADED);
        self.page_locked().or(failed).or_else(|| {
            let no_package = campaigns.modules().is_empty();
            match campaigns.active_campaign() {
                None if no_package && campaigns.all().is_empty() => {
                    Some("Add a campaign or a package to create entries.")
                }
                None if no_package => Some("Open a campaign or add a package to create entries."),
                _ => None,
            }
        })
    }

    pub fn create_blocked(&self, campaigns: &Campaigns) -> Option<String> {
        self.new_target(campaigns).err()
    }

    pub fn new_preview(&self, campaigns: &Campaigns) -> Result<String, String> {
        let (_, place) = self.new_target(campaigns)?;
        Ok(format!("{place}/{}", self.new_entry.file_name()))
    }

    /// The checked owner and the label that Copy uses for this folder.
    fn new_target(&self, campaigns: &Campaigns) -> Result<(Owner, String), String> {
        if let Some(why) = self.page_locked() {
            return Err(why.into());
        }
        let missing = "Choose a destination first.";
        let owner = self.new_owner(campaigns).ok_or(missing)?;
        let name = self.new_entry.name.trim();
        if name.is_empty() {
            return Err(NO_NAME.into());
        }
        if name.contains(['/', '\\', '\n', '\r']) || name == "." || name == ".." {
            return Err("Use a name without path separators or line breaks.".into());
        }
        let path = self.new_entry.path();
        let file = owner.root().map(|root| root.join(&path));
        let there = |(path, there): &(PathBuf, bool)| *there && Some(path) == file.as_ref();
        if self.name_taken(campaigns) || self.new_file.as_ref().is_some_and(there) {
            return Err(format!("{path} is already there."));
        }
        let destinations = splat_content_ui::copy_dialog::destinations(campaigns);
        let to = destinations
            .iter()
            .find(|to| to.owner() == owner.key())
            .ok_or(missing)?;
        Ok((owner, to.place(&destinations, &path)))
    }

    /// A plain note can take the path in New entry without adding a Library row.
    pub fn plain_note_added(&mut self) {
        self.new_file = None;
    }

    /// Look once for a file at the path of the new entry. The Library does not list each file.
    pub(super) fn look_at_new_file(&mut self, campaigns: &Campaigns) {
        let path = (self.form == Form::Entry).then(|| {
            let owner = self.new_owner(campaigns)?;
            Some(owner.root()?.join(self.new_entry.path()))
        });
        let path = path.flatten();
        if self.new_file.as_ref().map(|(known, _)| known) != path.as_ref() {
            self.new_file = path.map(|path| {
                let there = path.symlink_metadata().is_ok();
                (path, there)
            });
        }
    }

    /// The entry that has the file of the new one.
    fn taken(&self, campaigns: &Campaigns) -> Option<usize> {
        let owner = self.new_owner(campaigns)?;
        self.file_at(owner.key(), &self.new_entry.path())
    }

    pub fn name_taken(&self, campaigns: &Campaigns) -> bool {
        self.taken(campaigns).is_some()
    }

    /// Open the entry that is there. The form stays as a draft.
    pub fn open_taken(&mut self, campaigns: &Campaigns) {
        if let Some(at) = self.taken(campaigns) {
            self.open_beside_search(at);
        }
    }

    /// Close the form. The words of a changed form stay behind an Undo.
    pub fn close_new_entry(&mut self) {
        self.form = Form::Closed;
        let draft = std::mem::take(&mut self.new_entry);
        if !draft.changed() {
            return;
        }
        let name = draft.shown_name().to_owned();
        self.acts
            .discarded(NEW_ENTRY, name, move |desk: &mut World| {
                let (library, _) = desk.library();
                if library.new_entry.changed() {
                    return Err("The form holds another new entry.".into());
                }
                library.new_entry = draft.clone();
                library.open_new_entry();
                Ok(())
            });
    }

    /// Make the entry of the form. The form itself says why it waits.
    pub fn create_entry(&mut self, campaigns: &Campaigns) {
        if let Ok((owner, place)) = self.new_target(campaigns)
            && let Err(why) = self.create(campaigns, owner, &place)
        {
            self.acts.refuse(why);
        }
    }

    fn create(&mut self, campaigns: &Campaigns, owner: Owner, place: &str) -> Result<(), String> {
        let Some(loaded) = &self.loaded else {
            return Ok(());
        };
        let Some(root) = owner.root().map(Path::to_owned) else {
            return Ok(());
        };
        let text = note_text(self.new_entry.name.trim(), &self.new_entry.kind, None);
        let path = self.new_entry.path();
        owner.checked_file(&path)?;
        let used = !self.new_entry.not_used;
        #[allow(clippy::disallowed_methods, reason = "create an entry in a free file")]
        let created = loaded.whole.create(owner.key(), used, campaigns, || {
            save_entry(&root, &path, None, &text)
        });
        let ((entry, wrote), usage) = match created {
            Ok(created) => created,
            Err(why) => {
                // The package can have another choice than the one that was loaded.
                self.stale |= self.whole_package(Some(&owner));
                self.new_file = None;
                return Err(why);
            }
        };
        let active = matches!(usage, EntryUse::Active(..));
        let made = Made::new(wrote.into_act(), &root, owner.key(), campaigns, usage);
        let words = format!("Created “{}” in {place}.", entry.name);
        let label = format!("Undo create {} in {place}", entry.name);
        let file = root.join(&path);
        self.made(
            entry::file_object(&file),
            (entry.id, &entry.name),
            made,
            (words, label),
            None,
        );
        self.wrote();
        let creature = self.new_entry.kind == "creature";
        self.new_entry = NewEntry::default();
        self.form = Form::Closed;
        let Some(loaded) = &mut self.loaded else {
            return Ok(());
        };
        if active && let (Some(uses), Some(chosen)) = (&mut loaded.uses, &mut loaded.chosen) {
            uses.insert(entry.id);
            chosen.insert(entry.id);
        }
        let at = loaded.push(Note::from_entry(entry, text, owner));
        self.open_to_edit(at);
        if creature {
            self.focus = Some(Focus::Gap(ARMOR_CLASS));
        }
        Ok(())
    }

    /// The list of packages changes only without an open draft.
    pub fn open_package_form(&mut self, focus: PackageFocus) {
        if !self.leave_draft_or_refuse() {
            return;
        }
        self.show_form(Form::Packages);
        self.focus_package = Some(focus);
    }

    pub fn toggle_package_form(&mut self) {
        if self.form == Form::Packages {
            self.form = Form::Closed;
        } else if self.page_locked().is_none() {
            self.open_package_form(PackageFocus::Name);
        }
    }

    pub fn set_package_path(&mut self, words: &str) {
        if self.package.path != words {
            self.package.path = words.to_owned();
            self.package.refused = None;
            if let Some(copy) = self.package.copy.take() {
                self.package.previous_copy = Some(copy);
            }
            self.package._reader = None;
            self.package.naming = false;
        }
    }

    pub fn edit_new_package(&mut self, edit: impl FnOnce(&mut NewPackage)) {
        edit(&mut self.package.creation);
        self.form_changed(NEW_PACKAGE);
    }

    pub fn add_blocked(&self) -> Option<&'static str> {
        self.page_locked().or_else(|| {
            if self.package.copy.is_some() {
                return Some("Add it as a new package.");
            }
            let empty = self.package.path.trim().is_empty();
            empty.then_some("Choose a folder first.")
        })
    }

    pub fn register_blocked(&self) -> Option<&'static str> {
        let empty = self.package.copy_name.trim().is_empty();
        self.page_locked().or(empty.then_some(NO_NAME))
    }

    pub fn package_parent(&self, campaigns: &Campaigns) -> PathBuf {
        let form = self.package.creation.folder.clone();
        let parent = |path: &Path| path.parent().map(Path::to_path_buf);
        let last = || parent(&campaigns.modules().last()?.path);
        form.or_else(last)
            .or_else(|| parent(&campaigns.package_folder("new_package").ok()?))
            .unwrap_or_default()
    }

    /// The folder of the new package, and why it cannot be made.
    pub fn new_package(&self, campaigns: &Campaigns) -> (PathBuf, Option<&'static str>) {
        let form = &self.package.creation;
        let namespace = form.namespace();
        let folder = self.package_parent(campaigns).join(&namespace);
        let problem = || package_path_problem(&folder, &form.name, &namespace);
        let blocked = self.page_locked().or_else(problem);
        (folder, blocked)
    }

    pub fn discard_package(&mut self) {
        let draft = std::mem::take(&mut self.package.creation);
        if !draft.changed() {
            return;
        }
        self.acts
            .discarded(NEW_PACKAGE, "New package", move |desk: &mut World| {
                let (library, _) = desk.library();
                if library.package.creation.changed() {
                    return Err("The form holds another new package.".into());
                }
                library.package.creation = draft.clone();
                if library.page_locked().is_none() && !library.package.naming {
                    library.open_package_form(PackageFocus::Name);
                }
                Ok(())
            });
    }

    pub fn create_package(&mut self, campaigns: &mut Campaigns) {
        let (root, blocked) = self.new_package(campaigns);
        if blocked.is_some() {
            return;
        }
        let form = &self.package.creation;
        let created =
            campaigns.create_package(&root, &form.name, &form.namespace(), !form.not_used);
        match created {
            Err(why) => self.acts.refuse(why),
            Ok((module, not_chosen)) => {
                if let Some(why) = not_chosen {
                    let (name, path) = (&module.name, root.display());
                    let words = format!(
                        "Created “{name}” in {path}. Choose it in Campaign → Packages. {why}"
                    );
                    self.acts.warn(package_object(module.id), words);
                }
                self.wrote();
                self.view.scope = Scope::Package(module.id);
                self.package.creation = NewPackage::default();
                if self.package.path.is_empty() {
                    self.open_new_entry();
                }
            }
        }
    }

    pub fn add_package_folder(&mut self, campaigns: &mut Campaigns) {
        if self.add_blocked().is_none() {
            self.package.refused = self.add_folder(campaigns).err();
        }
    }

    fn add_folder(&mut self, campaigns: &mut Campaigns) -> Result<(), String> {
        let path = Path::new(self.package.path.trim());
        self.package._reader = Some(content::keep_campaign_reader(path, None));
        let module = local_module(path)?;
        let known = campaigns.registered_module(module.id);
        if let Some(original) = known.filter(|known| known.path != module.path) {
            let open = campaigns.active_id();
            let retry = self.package.previous_copy.take().is_some_and(|previous| {
                previous.id == module.id
                    && previous.path == module.path
                    && self.package.copy_campaign == open
            });
            if !retry {
                self.package.copy_name = format!("{} copy", original.name);
                let mut users = campaigns_that_choose(original, campaigns).into_iter();
                self.package.copy_not_used = users.any(|(id, _)| Some(id) == open);
            }
            self.package.copy_campaign = open;
            self.package.naming = false;
            self.package.copy = Some(module);
            return Ok(());
        }
        let id = module.id;
        campaigns.register_module(module)?;
        self.view.scope = Scope::Package(id);
        self.package_registered();
        Ok(())
    }

    fn package_registered(&mut self) {
        self.stale = true;
        let creation = std::mem::take(&mut self.package.creation);
        if !creation.changed() {
            self.form = Form::Closed;
        }
        self.package = Packages {
            creation,
            ..Packages::default()
        };
    }

    pub fn register_copied_package(&mut self, campaigns: &mut Campaigns) {
        if self.register_blocked().is_none()
            && let Err(why) = self.register_copy(campaigns)
        {
            self.acts.refuse(why);
        }
    }

    /// Give a copied folder its own ids, register it, and choose it for the campaign.
    fn register_copy(&mut self, campaigns: &mut Campaigns) -> Result<(), String> {
        let source = self
            .package
            .copy
            .as_ref()
            .ok_or("Choose the copied folder first.")?;
        let campaign = campaigns.active_campaign();
        let used = campaign.as_ref().filter(|_| !self.package.copy_not_used);
        self.package._reader = Some(content::keep_campaign_reader(&source.path, None));
        let (copy, choice) = PackageCopy::register(
            campaigns,
            Path::new(self.package.path.trim()),
            source,
            &self.package.copy_name,
            used.map(|open| open.id),
        )?;
        let module = copy.module.clone();
        let used = match (&campaign, &choice) {
            (None, _) => "",
            (_, Some(_)) => ", with every entry chosen for this campaign",
            (_, None) => ", with no entries chosen for this campaign",
        };
        self.package_registered();
        self.view.scope = Scope::All;
        self.wrote();
        let object = package_object(module.id);
        let place = campaigns.package_place(&module);
        let words = format!("Added “{}” in {place}{used}.", module.name);
        let mut files = copy.notes.edits.paths();
        files.extend(choice.as_ref().map(ChoiceWrite::file));
        let copied = Rc::new(Copied {
            copy,
            campaign: campaigns.open_at(),
            choice,
            rosters: RefCell::default(),
        });
        let offered = Rc::clone(&copied);
        let retiring = Rc::clone(&copied);
        self.did_checking(
            object,
            files,
            words,
            format!("Undo add {} in {place}", module.name),
            move |desk| {
                let ids = retiring.copy.notes.new_ids();
                let restored = retiring
                    .rosters
                    .borrow()
                    .as_ref()
                    .map(|edits| edits.restored_rosters(&ids))
                    .transpose()?
                    .unwrap_or_default();
                Self::check_retiring_ids(desk, Retiring::Reidentified(&ids), &restored)
            },
            move |library, campaigns| library.undo_copy(&copied, campaigns),
        );
        if offered.campaign.is_some() {
            self.acts.offer(
                format!("Use the copy in encounters · {place}"),
                move |desk: &mut World| {
                    let (library, campaigns) = desk.library();
                    if let Err(why) = library.use_copy(&offered, campaigns) {
                        library.acts.refuse(why);
                    }
                },
            );
        }
        Ok(())
    }

    fn undo_copy(&mut self, copied: &Copied, campaigns: &mut Campaigns) -> Result<(), String> {
        let module = &copied.copy.module;
        copied.check(campaigns)?;
        let open = campaigns.active_id().filter(|_| copied.choice.is_some());
        let users = campaigns_that_choose(module, campaigns);
        if let Some((_, name)) = users.iter().find(|(id, _)| Some(*id) != open) {
            return Err(format!(
                "{name} uses this package. Remove it from {name} first, then undo."
            ));
        }
        package_without_campaign(&module.path)?;
        let mut files = Vec::new();
        if let Some(choice) = &copied.choice {
            files.push(choice.undone()?);
        }
        let mut rosters = copied.rosters.borrow_mut();
        if let Some(rosters) = &*rosters {
            let paths = rosters.paths();
            self.may_undo(&paths)?;
            self.check_file_owners(&paths)?;
            files.extend(rosters.inverse_files()?);
        }
        copied.copy.undo_package(campaigns, files)?;
        *rosters = None;
        self.acts.changed(roster_object(module.id));
        self.acts.changed(unread_object(module.id));
        self.wrote();
        Ok(())
    }

    /// Point the encounters and groups of the campaign at the copy.
    fn use_copy(&mut self, copied: &Rc<Copied>, campaigns: &Campaigns) -> Result<(), String> {
        self.may_undo(&[])?;
        copied.check(campaigns)?;
        if copied.rosters.borrow().is_some() {
            return Err("Choose Undo source change before you try again.".into());
        }
        let Some(campaign) = campaigns.active_campaign() else {
            return Ok(());
        };
        let (edits, names, unread) = copied.copy.notes.use_in_rosters(
            &copied.copy.module,
            &campaign,
            campaigns.modules(),
            |files| self.may_change(files),
        )?;
        let words = match names.len() {
            0 if !unread.is_empty() => "No encounter or group changed.".to_owned(),
            0 => "No encounter or group uses the entries of the original package.".to_owned(),
            _ => format!(
                "These encounters and groups now use the copy: {}. Their names, counts and changes stay.",
                name_list(&names)
            ),
        };
        let id = copied.copy.module.id;
        let unread =
            (!unread.is_empty()).then(|| format!("Splat could not read {}.", name_list(&unread)));
        self.acts.changed(unread_object(id));
        if names.is_empty() {
            match unread {
                Some(unread) => self
                    .acts
                    .warn(unread_object(id), format!("{words} {unread}")),
                None => self.acts.say(roster_object(id), words),
            }
            return Ok(());
        }
        // The original offer belongs to this registration. While its switch
        // stands, only Undo can put back the sources needed for another try.
        let owner = package_object(id);
        let offer = self
            .acts
            .newest_first()
            .find(|act| act.object == owner)
            .and_then(|act| Some((act.id, act.offers.first()?.clone())));
        if let Some((_, (label, _))) = &offer {
            self.acts.withdraw(&owner, label);
        }
        let files = edits.paths();
        *copied.rosters.borrow_mut() = Some(edits);
        self.wrote();
        let copied = Rc::clone(copied);
        self.did(
            roster_object(id),
            files,
            words,
            "Undo source change".into(),
            move |library, campaigns| {
                copied.check(campaigns)?;
                let mut rosters = copied.rosters.borrow_mut();
                if let Some(edits) = &*rosters {
                    edits.undo()?;
                }
                *rosters = None;
                if let Some((registration, button)) = &offer
                    && let Some(act) = library.acts.show_result(*registration)
                {
                    act.offers.push(button.clone());
                }
                library.acts.changed(unread_object(id));
                library.wrote();
                Ok(())
            },
        );
        if let Some(unread) = unread {
            self.acts.warn(
                unread_object(id),
                format!(
                    "{unread} After repair, choose Undo source change. Then use the copy again."
                ),
            );
        }
        Ok(())
    }

    /// `losing` names the encounters and the groups that have creatures of this package.
    pub fn unregister(
        &mut self,
        module: &Module,
        losing: [Vec<String>; 2],
        campaigns: &mut Campaigns,
    ) {
        if self.page_locked().is_some() || !self.leave_draft() {
            return;
        }
        let mut labels = campaigns.labeled_packages();
        let label = labels.find(|(known, _)| known.id == module.id);
        let label = label.map_or_else(|| module.name.clone(), |(_, label)| label);
        drop(labels);
        let users = campaigns_that_choose(module, campaigns);
        let users: Vec<_> = users.into_iter().map(|(_, label)| label).collect();
        if let Err(why) = campaigns.unregister_module(module) {
            return self.acts.refuse(why);
        }
        let mut words = format!(
            "Removed “{label}” from Splat. Its files stay in {}.",
            module.path.display()
        );
        if !users.is_empty() {
            let users = name_list(&users);
            words.push_str(&format!(
                " {users} chose it, and cannot use its entries now."
            ));
        }
        let nouns = [
            ("encounter loses", "encounters lose"),
            ("group loses", "groups lose"),
        ];
        for (names, (one, many)) in losing.iter().zip(nouns) {
            if !names.is_empty() {
                let count = design::count(names.len(), one, many);
                words.push_str(&format!(" {count} creatures: {}.", name_list(names)));
            }
        }
        self.view.scope = Scope::default();
        self.stale = true;
        let module = module.clone();
        let id = design::ResultOrder::step(design::HasUndo::Now);
        self.acts.done_at(
            id,
            package_object(module.id),
            words,
            format!("Undo remove {label}"),
            move |desk: &mut World| {
                let (library, campaigns) = desk.library();
                if campaigns.registered_module(module.id).is_some()
                    || campaigns.unregistered_module(module.id) != Some(&module)
                {
                    return Err("Your list of packages changed. Nothing was undone.".into());
                }
                // Registration verifies identity. Undo also needs a present, usable folder.
                local_module(&module.path)?;
                campaigns.register_module(module.clone())?;
                library.stale = true;
                Ok(())
            },
        );
        let [encounters, groups] = losing;
        let names = [users, encounters, groups];
        if names.iter().any(|list| list.len() > LISTED_NAMES) {
            let removal = Rc::new(PackageRemoval { id, label, names });
            self.acts.offer("Show all names", move |desk: &mut World| {
                desk.library().0.removal = Rc::downgrade(&removal);
            });
        }
    }
}
