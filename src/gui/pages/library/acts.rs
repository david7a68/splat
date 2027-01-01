//! The acts on an entry. The tools of the reader and the menu of a row show one list of them.
use crate::gui::pages::{encounters::add_to, screen::placement, world};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{FileId, Form, Library, Note, OPEN_NEEDS_ONE_FILE, Owner, Scope};
use gpui::{AnyElement, Context, ParentElement, SharedString, Window};
use uuid::Uuid;

const NEEDS_COPY: &str =
    "Copy it to this campaign first. An NPC note links to a creature the campaign owns.";
const NEEDS_CAMPAIGN: &str = "Open a campaign first. An NPC note belongs to a campaign.";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Act {
    Edit,
    AddToDraft,
    Fight,
    AddToEncounter,
    Pin,
    World,
    Encounters,
    Copy,
    NpcNote,
    Choose,
    Lookup,
    Rename,
    Delete,
}

/// An act that the entry has now.
pub(super) struct Offer {
    pub act: Act,
    pub label: SharedString,
    /// The accessible name.
    pub name: SharedString,
    pub icon: Option<&'static str>,
    /// Why it waits.
    pub blocked: Option<SharedString>,
}

enum Fight {
    Start(crate::world::StartFight),
    Add(crate::world::AddToFight),
    Draft(Uuid),
}

/// What the creature can join, the words of the act, and why it waits.
fn fight(root: &SplatRoot, at: usize, draft: bool) -> Option<(Fight, String, Option<String>)> {
    let app = &root.app;
    let library = &app.library;
    app.campaigns.active_id()?;
    let loaded = library.loaded.as_ref()?;
    let note = &loaded.notes[at];
    let entry = note.entry.as_ref()?;
    if entry.kind != "creature"
        || !loaded.in_scope(at, Scope::Uses)
        || root.app.shares_library_id(at)
    {
        return None;
    }
    let index = app.lookup.index()?;
    let place = index.position(entry.id)?;
    let unsaved = library.entry_locked(at).map(str::to_owned);
    let from = add_to::From::Library;
    if draft {
        let (key, name) = app.encounters.library_destination()?;
        let waits = unsaved.or_else(|| add_to::direct_blocked(root, from, entry.id));
        return Some((Fight::Draft(key), format!("Add to {name}"), waits));
    }
    let fight = crate::world::start_fight(&index.items[place], &index)?;
    Some(match app.encounters.run() {
        Some(run) => (
            Fight::Add(fight.addition(entry.id)?),
            "Add to fight".into(),
            unsaved.or_else(|| run.add_to_fight_reason(entry)),
        ),
        None => {
            let waits = unsaved
                .or_else(|| app.encounters.unplanned_blocked(&fight))
                .or_else(|| add_to::miscounted(root, from, entry.id));
            (Fight::Start(fight), "Start fight".into(), waits)
        }
    })
}

impl Offer {
    fn new<B: Into<SharedString>>(
        act: Act,
        label: impl Into<SharedString>,
        blocked: Option<B>,
    ) -> Self {
        let label = label.into();
        Self {
            act,
            name: label.clone(),
            label,
            icon: None,
            blocked: blocked.map(Into::into),
        }
    }

    pub(super) fn menu_label(&self, root: &SplatRoot, id: Option<Uuid>) -> SharedString {
        match (self.act, id) {
            (Act::AddToDraft | Act::Fight | Act::AddToEncounter, Some(id)) => {
                add_to::menu_label(root, add_to::From::Library, id, &self.label)
            }
            _ => self.label.clone(),
        }
    }

    fn named(self, icon: &'static str, name: impl Into<SharedString>) -> Self {
        Self {
            icon: Some(icon),
            name: name.into(),
            ..self
        }
    }
}

/// The acts in their order. The reader has its own switch for `Edit`.
pub(super) fn offers(root: &SplatRoot, at: usize) -> Vec<Offer> {
    let (library, campaigns) = (&root.app.library, &root.app.campaigns);
    let Some(note) = library.loaded.as_ref().map(|all| &all.notes[at]) else {
        return Vec::new();
    };
    let held = library.entry_locked(at);
    let one_file = root
        .app
        .shares_library_id(at)
        .then_some(OPEN_NEEDS_ONE_FILE);
    let mut offers = Vec::new();
    let paged = note.has_own_page() && one_file.is_none();
    if note.owner.editable() && note.fault.is_none() && !(paged && library.selected() != Some(at)) {
        // It goes on with an unsaved draft of the entry.
        let held = library.page_locked();
        let held = held.filter(|_| library.selected() != Some(at));
        offers.push(Offer::new(Act::Edit, "Edit", held));
    }
    let Some(entry) = &note.entry else {
        return offers;
    };
    let (kind, name) = (entry.kind.as_str(), &entry.name);
    let from = add_to::From::Library;
    let copies = add_to::copies(root, from, entry.id);
    for (act, draft) in [(Act::AddToDraft, true), (Act::Fight, false)] {
        let Some((fight, label, blocked)) = fight(root, at, draft) else {
            continue;
        };
        let (icon, name) = match fight {
            Fight::Draft(_) => (
                icons::ADD,
                add_to::menu_label(root, from, entry.id, &label).to_string(),
            ),
            Fight::Start(_) => (icons::RUN, format!("Start a fight with {copies}{name}")),
            Fight::Add(_) => (icons::ADD, format!("Add {name} to the fight")),
        };
        offers.push(Offer::new(act, label, blocked).named(icon, name));
    }
    if offers.iter().any(|offer| offer.act == Act::Fight) {
        let waits = held
            .map(str::to_owned)
            .or_else(|| add_to::blocked(root, from, entry.id));
        let add = Offer::new(Act::AddToEncounter, add_to::LABEL, waits);
        offers.push(add.named(icons::ADD, format!("Add {copies}{name} to an encounter…")));
    }
    if let Some((_, blocked)) = placement::pins(root, entry.id) {
        let pin = Offer::new(Act::Pin, placement::PIN, one_file.or(blocked));
        offers.push(pin.named(icons::PIN, placement::PIN_NAME));
    }
    let campaign = matches!(note.owner, Owner::Campaign(_));
    if campaign && kind == "world" {
        offers.push(Offer::new(Act::World, "Open in World", one_file.or(held)));
    } else if note.has_own_page() {
        let open = Offer::new(Act::Encounters, "Open in Encounters", one_file.or(held));
        offers.push(open);
    }
    let content = crate::lookup::is_content(entry);
    if content {
        let nowhere = campaigns.modules().is_empty() && campaigns.all().is_empty();
        let nowhere = nowhere.then_some("Add a campaign or a package to copy entries into.");
        offers.push(Offer::new(Act::Copy, "Copy to…", nowhere.or(held)));
    }
    if kind == "creature" {
        let waits = match campaigns.active_id() {
            _ if campaign => None,
            None => Some(NEEDS_CAMPAIGN),
            Some(_) => Some(NEEDS_COPY),
        };
        offers.push(Offer::new(
            Act::NpcNote,
            "Make NPC note",
            waits.or(one_file).or(held),
        ));
    }
    if let Some(label) = library.choose_label(at, campaigns) {
        offers.push(Offer::new(Act::Choose, label, held));
    }
    if content {
        offers.push(Offer::new(Act::Lookup, "Open in Lookup", one_file));
    }
    if campaigns.active_id().is_none() {
        offers.sort_by_key(|offer| offer.blocked.is_some());
    }
    if campaign && content && kind != "world" && !note.has_own_page() {
        offers.push(Offer::new(Act::Rename, "Rename…", one_file.or(held)));
    }
    if note.owner.editable() && !note.is_manifest() {
        offers.push(Offer::new(Act::Delete, "Delete entry", held));
    }
    offers
}

/// F2 on the page: the open entry, or why it waits.
pub(crate) fn rename(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let library = &root.app.library;
    let open = library.selected().zip(library.open_note());
    let Some((at, note)) = open.filter(|_| library.form == Form::Closed) else {
        return false;
    };
    let target = target(note);
    let has = offers(root, at)
        .iter()
        .any(|offer| offer.act == Act::Rename);
    if has {
        run(root, &target, Act::Rename, window, cx);
    }
    has
}

/// The entry that a tool or a command acts on: its file, and its id unless Splat cannot read it.
#[derive(Clone)]
pub(super) struct Target {
    file: FileId,
    id: Option<Uuid>,
    // The name dialog can outlive a catalogue reload, even a rename with the same ID.
    text: crate::content::SharedText,
}

pub(super) fn target(note: &Note) -> Target {
    Target {
        file: note.file(),
        id: note.entry.as_ref().map(|entry| entry.id),
        text: note.text.clone(),
    }
}

/// A catalogue reload can move the row or replace the entry while a menu or question is open.
fn available(root: &mut SplatRoot, target: &Target, act: Act) -> Result<usize, String> {
    let Target { file, id, text } = target;
    let loaded = root.app.library.loaded.as_ref();
    let at = loaded.and_then(|loaded| {
        let at = loaded.file(file.0, &file.1)?;
        let note = &loaded.notes[at];
        if act == Act::NpcNote && note.text != *text {
            return None;
        }
        let entry = note.entry.as_ref();
        (entry.map(|entry| entry.id) == *id).then_some(at)
    });
    let offer = at.and_then(|at| {
        let mut offers = offers(root, at).into_iter();
        Some((at, offers.find(|offer| offer.act == act)?))
    });
    let Some((at, offer)) = offer else {
        return Err(if act == Act::NpcNote {
            Library::npc_source_changed(&file.1)
        } else {
            "This entry changed. Open its menu again.".into()
        });
    };
    if let Some(why) = offer.blocked {
        if act == Act::NpcNote {
            return Err(format!(
                "Could not create the NPC note from {}. {why}",
                file.1
            ));
        }
        return Err(why.to_string());
    }
    if act == Act::Delete {
        world::protect(root);
    }
    Ok(at)
}

pub(super) fn run(
    root: &mut SplatRoot,
    target: &Target,
    act: Act,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    cx.notify();
    let at = match available(root, target, act) {
        Ok(at) => at,
        Err(why) => return root.app.library.acts.refuse(why),
    };
    let library = &mut root.app.library;
    library.acts.take_refusal();
    if act == Act::Choose && library.dirty() && !library.press(at) {
        return;
    }
    let entry = library
        .loaded
        .as_ref()
        .and_then(|all| all.notes[at].entry.clone());
    match act {
        Act::Edit => library.edit(at),
        Act::AddToDraft | Act::Fight => {
            if let Some((fight, ..)) = fight(root, at, act == Act::AddToDraft) {
                join(root, at, fight);
            }
        }
        Act::AddToEncounter => {
            if let Some(why) = library.add_refused(at) {
                return library.acts.refuse(why);
            }
            if let Some(entry) = entry {
                add_to::ask(root, entry.id, add_to::From::Library, cx);
            }
        }
        Act::Pin => {
            if let Some((file, _)) = entry.and_then(|entry| placement::pins(root, entry.id)) {
                placement::pin_file(root, &file, window, cx);
            }
        }
        Act::World => entry
            .into_iter()
            .for_each(|entry| root.app.show_in_world(entry.id)),
        Act::Encounters => {
            let opened = entry.map(|entry| root.app.edit_encounter(entry.id, None));
            if let Some(Err(why)) = opened {
                root.app.library.acts.refuse(why);
            }
        }
        Act::Copy => library.copy(at),
        Act::NpcNote => {
            let index = root.app.lookup.index();
            if let Err(why) = library.make_npc_note(at, index.as_deref(), None) {
                if crate::world::entry_name_error(&why)
                    && let Some(entry) = entry
                {
                    root.pages.library.npc = Some(NpcName {
                        target: target.clone(),
                        words: entry.name.clone(),
                        creature: entry.name.clone(),
                        error: Some((why, index.as_ref().map(|index| index.generation()))),
                        focus: true,
                    });
                } else {
                    library.acts.refuse(why);
                }
            }
        }
        Act::Choose => library.choose(at, &root.app.campaigns),
        Act::Lookup => {
            if let Some(file) = library.note_file(at) {
                root.app.open_library_file(&file);
            }
        }
        Act::Rename => {
            library.press(at);
            let path = library
                .loaded
                .as_ref()
                .map(|all| all.notes[at].path.clone());
            // Links use the name of the file. When that is another one, only the entry gets a name.
            let same = entry
                .as_ref()
                .zip(path.as_deref())
                .is_some_and(|(entry, path)| {
                    crate::world::files::path_and_stem(path).1 == entry.name
                });
            if !same {
                return library.edit_name(at);
            }
            let index = root.app.lookup.index();
            let note = index
                .zip(entry)
                .zip(path)
                .and_then(|((index, entry), path)| {
                    crate::world::files::Note::of_entry(&index, entry.id, &path)
                });
            match note {
                Some(note) => world::files::ask_name(root, note),
                None => {
                    let why = "Splat still reads this campaign. Try again in a moment.";
                    root.app.library.acts.refuse(why);
                }
            }
        }
        Act::Delete => {
            let plan = match library.plan_delete(at) {
                Ok(plan) => plan,
                Err(why) => return library.acts.refuse(why),
            };
            let target = target.clone();
            root.delete_note(plan, move |root, plan| {
                let at = match available(root, &target, Act::Delete) {
                    Ok(at) => at,
                    Err(why) => return root.app.library.acts.refuse(why),
                };
                let library = &mut root.app.library;
                if library.dirty() && !library.press(at) {
                    return;
                }
                match library.delete_entry(at, plan) {
                    Ok(()) => root.pages.library.to_list = true,
                    Err(why) => library.acts.refuse(why),
                }
            });
        }
    }
}

pub(super) struct NpcName {
    target: Target,
    creature: String,
    words: String,
    /// A create can find a file before the current index sees it.
    error: Option<(String, Option<u64>)>,
    focus: bool,
}

impl NpcName {
    fn destination(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Result<String, String> {
        if let Some((why, seen)) = &self.error
            && crate::world::entry_name_error(why)
        {
            if index.is_none_or(|index| Some(index.generation()) == *seen) {
                return Err(why.clone());
            }
            self.error = None;
        }
        match index {
            Some(index) => crate::world::npc_destination(index, &self.words),
            None if self.words.trim().is_empty() => Err(crate::world::EMPTY_ENTRY_NAME.into()),
            None => Ok(crate::world::new_entry_path(
                None,
                &self.words,
                &crate::world::WorldType::NPC,
            )),
        }
    }
}

fn create_npc(root: &mut SplatRoot) {
    let Some(mut form) = root.pages.library.npc.take() else {
        return;
    };
    let index = root.app.lookup.index();
    if form.destination(index.as_deref()).is_err() {
        root.pages.library.npc = Some(form);
        return;
    }
    let result = available(root, &form.target, Act::NpcNote).and_then(|at| {
        let library = &mut root.app.library;
        library.acts.take_refusal();
        library.make_npc_note(at, index.as_deref(), Some(&form.words))
    });
    if let Err(why) = result {
        form.focus = crate::world::entry_name_error(&why);
        form.error = Some((why, index.as_ref().map(|index| index.generation())));
        root.pages.library.npc = Some(form);
    }
}

pub(super) fn npc_dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = root.pages.library.npc.as_mut()?;
    let close = |root: &mut SplatRoot| root.pages.library.npc = None;
    let field = kit::TextField::new("library-npc-name", form.words.clone())
        .focus_selected(std::mem::take(&mut form.focus))
        .on_change(kit::on_edit(cx, |root, words: &str| {
            if let Some(form) = &mut root.pages.library.npc {
                words.clone_into(&mut form.words);
                form.error = None;
            }
        }))
        .on_enter(kit::on_act(cx, create_npc));
    let title = format!("Make an NPC note for “{}”", form.creature);
    let destination = form.destination(root.app.lookup.index().as_deref());
    let blocked = destination.as_ref().err().cloned();
    let error = blocked
        .clone()
        .or_else(|| form.error.as_ref().map(|(why, _)| why.clone()));
    let help = destination
        .ok()
        .filter(|_| error.is_none())
        .map(|path| format!("Will create {path}").into());
    let dialog = kit::Dialog::new("library-npc", title)
        .child(field.field("NPC name", error.map(Into::into), help))
        .on_escape(kit::on_act(cx, close))
        .on_save(kit::on_act(cx, create_npc))
        .action(
            kit::Button::quiet("library-npc-cancel", "Cancel").on_click(kit::clicked(cx, close)),
        )
        .action(
            kit::Button::primary("library-npc-create", "Create NPC note")
                .blocked(blocked)
                .on_click(kit::clicked(cx, create_npc)),
        );
    Some(dialog.present(window, cx))
}

fn join(root: &mut SplatRoot, at: usize, fight: Fight) {
    if !matches!(fight, Fight::Start(_))
        && let Some(why) = root.app.library.add_refused(at)
    {
        return root.app.library.acts.refuse(why);
    }
    match fight {
        Fight::Draft(key) => {
            if let Some(loaded) = &root.app.library.loaded
                && let Some(entry) = loaded.notes[at].entry.clone()
                && let Ok(count) = add_to::count(root, add_to::From::Library, entry.id)
            {
                let creature = (entry.id, entry.name.as_str(), loaded.name_with_folder(at));
                super::add_to_draft(root, key, creature, &entry.path, count);
            }
        }
        Fight::Start(mut fight) => {
            if let Some(id) = fight.creature {
                match add_to::count(root, add_to::From::Library, id) {
                    Ok(n) => fight.count = n,
                    Err(why) => return root.app.library.acts.refuse(why),
                }
            }
            root.app.start_fight_with(&fight)
        }
        Fight::Add(add) => {
            let Some(index) = root.app.lookup.index() else {
                return;
            };
            if let Err(why) = root.app.add_from_reader(&index, &add) {
                return root.app.library.acts.refuse(why);
            }
            if let Some(run) = root.app.encounters.run_mut() {
                run.say_added("library");
            }
        }
    }
}

/// The acts as the commands of a row, with the link of the row and the ways to its file.
pub(super) fn commands(
    root: &SplatRoot,
    at: usize,
    link: kit::RowCommand<SplatRoot>,
) -> Vec<kit::RowCommand<SplatRoot>> {
    let loaded = root.app.library.loaded.as_ref();
    let Some(note) = loaded.map(|loaded| &loaded.notes[at]) else {
        return Vec::new();
    };
    let offers = offers(root, at);
    let target = target(note);
    let mut common = vec![link];
    let library = &root.app.library;
    let shown = library.selected() == Some(at);
    if let Some(folder) = note.owner.root()
        && !(shown && library.owner_refused())
    {
        let obsidian = if shown {
            library.obsidian && library.disk.is_none()
        } else {
            matches!(note.owner, Owner::Campaign(_))
        };
        let [edit, show, earlier] = kit::OpenFile::commands(folder.join(&note.path));
        if obsidian && note.fault.is_none() {
            common.push(edit);
        }
        common.extend([show, earlier]);
    }
    let command = |offer: Offer| {
        let (act, target) = (offer.act, target.clone());
        let press = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<_>| {
            run(root, &target, act, window, cx);
        };
        let command = match act {
            Act::Rename => kit::RowCommand::rename(press),
            Act::Delete => {
                kit::RowCommand::keyed(kit::RowAction::Delete, offer.label, press).destructive()
            }
            Act::Lookup => kit::RowCommand::keyed(kit::RowAction::Beside, offer.label, press),
            Act::Pin => {
                let clue = note
                    .entry
                    .as_ref()
                    .and_then(|entry| placement::file_clue(root, entry.id));
                placement::pin_item(placement::PIN_MENU, clue, press)
            }
            _ => kit::RowCommand::menu(
                offer.menu_label(root, note.entry.as_ref().map(|entry| entry.id)),
                press,
            ),
        };
        command.blocked(offer.blocked)
    };
    offers.into_iter().map(command).chain(common).collect()
}
