//! Each editor provides its checkpoint and the decisions that depend on its work.
//! Keep and restore share one call because they share the editor's baseline.
mod close;
mod settings;

use crate::gui::{SplatRoot, pages};
use crate::{
    PageTab, CampaignTab, Page, SettingsTab, Splat, StateContext,
    copy_dialog::CopyDialog,
    design::{Status, colors, icons},
    encounters, party, sessions, timeline, world,
};
pub(super) use close::resume;
pub(crate) use close::{CloseReview, resume_campaign_repair, resume_repair};
pub(crate) use settings::{SettingsForm};
use splat_campaign::campaign::Campaign;
use splat_content::recovery::{Drafts, Editor, key};
use std::collections::BTreeMap;

/// Owner of one line of the close prompt. A page alone cannot distinguish a
/// Library draft from a Lookup draft beside the Library, or a scene from a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseWork {
    AddCampaign,
    Library,
    Entry,
    Packages,
    Settings(SettingsForm),
    Session(sessions::page::CloseWork),
    WorldNpc,
    LookupNpc,
    Lookup(uuid::Uuid),
    World(uuid::Uuid),
    CampaignRepair,
    WorldRepair,
    EncounterDraft,
    SessionFiles,
    Timeline,
    RecordingKey,
    Run,
    Sync { loses: bool },
    Character,
    PartyInventory,
    PartyAction,
    PartySync,
    Recovery,
    Background,
}

pub(crate) struct Edit {
    pub(crate) reader: &'static str,
    pub(crate) id: uuid::Uuid,
    pub(crate) name: String,
    pub(crate) owner: CloseWork,
}
type ReaderOwner = fn(uuid::Uuid) -> CloseWork;

/// The action belongs to the owner that supplied a rail line. Its displayed
/// words can change without redirecting a click to another draft.
#[derive(Clone, Copy)]
pub(super) enum RailAction {
    Resume(CloseWork),
    Encounter,
    Creature,
    SyncStopped,
    SyncConflict(party::SheetOwner),
}

const LIBRARY_DRAFT: &str = "Library draft";
pub(crate) const WORLD_DRAFT: &str = "World draft";
const WORLD_REPAIR_DRAFT: &str = "World repair draft";
const CAMPAIGN_DRAFT: &str = "Package selections draft";

type Lines = Vec<(String, CloseWork)>;
type Form = (CloseWork, &'static str, &'static str);
type StatusLine = (Status<'static>, Option<RailAction>);

enum Storage {
    Global(fn(&mut Splat, &mut Drafts)),
    ActiveOrGlobal(fn(&mut Splat, &mut Drafts, &StateContext)),
    Campaign(fn(&mut Splat, &mut pages::States, &mut Drafts, &Campaign)),
}

// The order of warnings differs from the order in which editors must restore.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Block {
    Fight,
    Recording,
    Processing,
    Apply,
    Sheets,
    Inventory,
    Action,
    Rest,
    Session,
    Timeline,
    Changes,
}

type Lock = Option<(Block, &'static str)>;

fn changes(dirty: bool) -> Lock {
    dirty.then_some((
        Block::Changes,
        "Save or discard your changes to change campaigns.",
    ))
}

/// Restore order must not dictate which edit Keep editing opens. Within a
/// section keep the order the editor supplied (for example, party members).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Source,
    Settings(u8),
    CampaignRepair,
    Repairs,
    Cards,
    Edits,
    Prep,
    Sync,
    Party,
    Run,
    Sessions,
    Character,
    LibraryForms,
    Timeline,
    Jobs,
    Credentials,
    RailSettings(u8),
    Warnings,
    SheetWarnings,
}

struct Rows<T>(BTreeMap<Section, Vec<T>>);

impl<T> Rows<T> {
    fn new() -> Self {
        Self(BTreeMap::new())
    }
    fn at(&mut self, section: Section) -> &mut Vec<T> {
        self.0.entry(section).or_default()
    }
    fn finish(self) -> Vec<T> {
        self.0.into_values().flatten().collect()
    }
}

fn draft(word: &'static str, action: RailAction) -> StatusLine {
    (
        Status {
            icon: icons::DRAFT,
            word,
            color: colors().document.unsaved,
        },
        Some(action),
    )
}

type Flush = (u8, fn(&mut Splat));

struct Registration {
    recover: Storage,
    flush: Option<Flush>,
    lock: fn(&Splat, bool) -> Lock,
    forms: fn(&Splat, bool, &mut Rows<Form>),
    settings: &'static [(u8, SettingsForm)],
    close: fn(&Splat, &mut Rows<(String, CloseWork)>),
    rail: fn(&Splat, &mut Rows<StatusLine>),
}

impl Registration {
    /// The local copy alone protects these fields. A failed write always gets
    /// the file warning, even when no editor has its own close row.
    fn local(recover: Storage, settings: &'static [(u8, SettingsForm)]) -> Self {
        Self {
            recover,
            settings,
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |_, _| {},
            rail: |_, _| {},
        }
    }
}

fn register(editor: Editor) -> Registration {
    use crate::CombatFolder;
    use Editor::*;
    use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};
    use SettingsForm as Form;
    use Storage::{ActiveOrGlobal, Campaign, Global};
    match editor {
        Campaigns => Registration::local(
            Global(|app, d| app.campaigns.recover(d, &app.dndbeyond)),
            &[(6, Form::CampaignDetails)],
        ),
        Recording => Registration {
            settings: &[(7, Form::Recording)],
            recover: Global(|app, d| app.processing.recover(d)),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |app, rows| {
                // Credentials never go into the local copy.
                if let Some(words) = app.processing.key_close_warning() {
                    rows.at(Section::Credentials)
                        .push((words, CloseWork::RecordingKey));
                }
            },
            rail: |_, _| {},
        },
        Library => Registration {
            settings: &[],
            recover: ActiveOrGlobal(|app, d, _| app.library.recover(d, &app.campaigns)),
            flush: None,
            lock: |app, _| changes(app.library.dirty()),
            forms: |app, _, forms| {
                if app.library.package_draft() {
                    forms.at(Section::LibraryForms).push((
                        CloseWork::Packages,
                        "Package draft",
                        "Finish the package form before changing campaigns.",
                    ));
                }
                if app.library.entry_draft() {
                    forms.at(Section::LibraryForms).push((
                        CloseWork::Entry,
                        "Entry draft",
                        "Finish the new entry before changing campaigns.",
                    ));
                }
            },
            close: |app, rows| {
                if let Some((name, owner)) = app.library.draft_place() {
                    rows.at(Section::Source).push((
                        format!("\u{201c}{name}\u{201d} in {owner} has unsaved changes."),
                        CloseWork::Library,
                    ));
                }
            },
            rail: |app, rail| {
                if app.library.dirty() {
                    rail.at(Section::Source)
                        .push(draft(LIBRARY_DRAFT, Resume(CloseWork::Library)));
                }
            },
        },
        Copy => Registration::local(
            ActiveOrGlobal(|app, d, ctx| {
                CopyDialog::recover(&mut app.copy_dialog, d, &app.campaigns, ctx)
            }),
            &[],
        ),
        Sessions => Registration {
            settings: &[(2, Form::SessionFolder)],
            recover: Campaign(|app, _, d, _| app.sessions.recover(d)),
            flush: Some((0, |app| app.sessions.flush())),
            lock: |app, switching| {
                if app.sessions.recording() {
                    Some((Block::Recording, "Stop the recording to change campaigns."))
                } else if app.sessions.processing() {
                    Some((
                        Block::Processing,
                        "Wait for processing to finish, or cancel it, to change campaigns.",
                    ))
                } else if app.sessions.busy_with_edit() {
                    Some((
                        Block::Session,
                        "Resolve the unsaved session file to change campaigns.",
                    ))
                } else {
                    changes(switching && app.sessions.holds_campaign())
                }
            },
            forms: |app, switching, forms| {
                if !switching {
                    return;
                }
                use sessions::page::{CampaignForm, CloseWork as Session};
                forms
                    .at(Section::Sessions)
                    .extend(app.sessions.campaign_forms().map(|form| {
                        let (target, word, reason) = match form {
                            CampaignForm::Session => (
                                Session::Form,
                                "Session draft",
                                "Finish the session details before changing campaigns.",
                            ),
                            CampaignForm::Template => (
                                Session::NewTemplate,
                                "Template draft",
                                "Finish the new template before changing campaigns.",
                            ),
                            CampaignForm::Scene => (
                                Session::Scene,
                                "Scene draft",
                                "Finish the new scene before changing campaigns.",
                            ),
                        };
                        (CloseWork::Session(target), word, reason)
                    }));
            },
            close: |app, rows| {
                rows.at(Section::Sessions).extend(
                    app.sessions
                        .close_items()
                        .into_iter()
                        .map(|(line, work)| (line, CloseWork::Session(work))),
                );
                if app.sessions.recording() {
                    rows.at(Section::Jobs).push((
                        "Closing stops the recording. What is recorded so far is kept.".to_owned(),
                        CloseWork::Background,
                    ));
                }
                if app.sessions.processing() {
                    rows.at(Section::Jobs).push((
                        "Closing stops processing. What is done is kept. Continue processing goes on from there.".to_owned(),
                        CloseWork::Background,
                    ));
                }
            },
            rail: |app, rail| {
                let c = colors();
                if app.sessions.folder_missing() {
                    rail.at(Section::Warnings).push((
                        Status {
                            icon: icons::WARN,
                            word: "Session folder not found",
                            color: c.result.warning,
                        },
                        Some(Resume(CloseWork::SessionFiles)),
                    ));
                }
            },
        },
        Timeline => Registration {
            settings: &[],
            recover: Campaign(|app, _, d, _| app.timeline.recover(d)),
            flush: Some((2, |app| {
                crate::timeline::checks::settle_length(&mut app.timeline, None);
                app.timeline.run_open = app.encounters.has_run();
                app.timeline.save();
            })),
            lock: |app, switching| {
                if app.timeline.not_saved() {
                    Some((
                        Block::Timeline,
                        "Resolve the unsaved Timeline file to change campaigns.",
                    ))
                } else {
                    changes(switching && app.timeline.unsaved())
                }
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                if app.timeline.not_saved() {
                    rows.at(Section::Timeline).push((
                        "The timeline is not saved.".to_owned(),
                        CloseWork::Timeline,
                    ));
                }
            },
            rail: |app, rail| {
                let c = colors();
                if app.timeline.unreadable().is_some() {
                    rail.at(Section::Warnings).push((
                        Status {
                            icon: icons::ERROR,
                            word: "Timeline not readable",
                            color: c.document.invalid,
                        },
                        Some(Resume(CloseWork::Timeline)),
                    ));
                }
                let filing = app
                    .run_fact
                    .as_ref()
                    .is_some_and(|fact| !matches!(fact.state, timeline::RunState::Ended(_)));
                if filing && app.old_session {
                    rail.at(Section::Warnings).push((
                        sessions::page::NotTonight::rail(),
                        Some(Resume(CloseWork::SessionFiles)),
                    ));
                }
            },
        },
        World => Registration {
            settings: &[],
            recover: Campaign(|app, _, d, active| {
                app.world_page
                    .recover(d, active, app.lookup.index().as_deref())
            }),
            flush: Some((1, |app| app.world_page.reader.texts().save_pending())),
            lock: |app, _| {
                changes(
                    app.world_page.dirty()
                        || app.world_page.has_generated()
                        || app.world_page.reader.has_unsaved_edits(),
                )
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                if app.world_page.dirty() {
                    rows.at(Section::Repairs).push((
                        "A World note repair has unsaved changes.".into(),
                        CloseWork::WorldRepair,
                    ));
                }
                if let Some(name) = app.world_page.held_npc() {
                    rows.at(Section::Cards).push((
                        format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                        CloseWork::WorldNpc,
                    ));
                }

                for Edit { name, owner, .. } in app.world_edits() {
                    rows.at(Section::Edits).push((
                        format!("Edits to \u{201c}{name}\u{201d} are not saved."),
                        owner,
                    ));
                }
            },
            rail: |app, rail| {
                if app.world_page.dirty() {
                    rail.at(Section::Repairs).push(draft(
                        WORLD_REPAIR_DRAFT,
                        Resume(CloseWork::WorldRepair),
                    ));
                }
                if app.world_page.has_generated() {
                    rail.at(Section::Cards)
                        .push(draft(world::page::UNSAVED_NPC, Resume(CloseWork::WorldNpc)));
                }
            },
        },
        Threads => Registration::local(
            Campaign(|_, pages, d, active| pages.world.recover_threads(d, active.id)),
            &[],
        ),
        Lookup => Registration {
            settings: &[],
            recover: Campaign(|app, _, d, _| app.lookup.recover(d)),
            flush: None,
            lock: |app, _| {
                changes(
                    app.lookup.generated_name().is_some() || app.lookup.reader.has_unsaved_edits(),
                )
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                if let Some(name) = app.lookup.generated_name() {
                    rows.at(Section::Cards).push((
                        format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                        CloseWork::LookupNpc,
                    ));
                }
            },
            rail: |app, rail| {
                if app.lookup.generated_name().is_some() {
                    rail.at(Section::Cards).push(draft(
                        world::page::UNSAVED_NPC,
                        Resume(CloseWork::LookupNpc),
                    ));
                }
            },
        },
        SlashNpcs => {
            Registration::local(Campaign(|_, pages, d, _| pages.slash_npcs.recover(d)), &[])
        }
        Packages => Registration {
            settings: &[(0, Form::Packages)],
            recover: Campaign(|app, _, d, _| app.campaign_content.recover(d)),
            flush: None,
            lock: |app, _| {
                if app.campaign_content.applying() {
                    Some((Block::Apply, "Wait until Apply has finished."))
                } else {
                    changes(app.campaign_content.dirty())
                }
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                if let Some(path) = app.campaign_content.dirty_repairs().next() {
                    rows.at(Section::CampaignRepair).push((
                        format!("The repair of {path} has unsaved changes."),
                        CloseWork::CampaignRepair,
                    ));
                }
            },
            rail: |app, rail| {
                if app.campaign_content.dirty_repairs().next().is_some() {
                    rail.at(Section::CampaignRepair).push(draft(
                        "Repair drafts",
                        Resume(CloseWork::CampaignRepair),
                    ));
                }
            },
        },
        RunSettings => Registration::local(
            Campaign(|app, _, d, _| app.encounters.recover_settings(d)),
            &[
                (1, Form::RunSettings),
                (3, Form::CombatFolder(CombatFolder::Runs)),
                (4, Form::CombatFolder(CombatFolder::Encounters)),
                (5, Form::CombatFolder(CombatFolder::Groups)),
            ],
        ),
        Encounters => Registration {
            settings: &[],
            recover: Campaign(|app, pages, d, _| pages.encounters.recover(&mut app.encounters, d)),
            flush: None,
            lock: |app, switching| {
                changes(if switching {
                    app.encounters.dirty()
                } else {
                    app.encounters.draft_dirty()
                })
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                let name = app.encounters.draft_name().unwrap_or_default();
                if app.encounters.encounter_dirty() {
                    rows.at(Section::Prep).push((
                        format!(
                            "{} \u{201c}{name}\u{201d} has unsaved changes.",
                            app.encounters.draft_kind()
                        ),
                        CloseWork::EncounterDraft,
                    ));
                }
                if app.encounters.creature_dirty() {
                    rows.at(Section::Prep).push((
                        format!("A creature in \u{201c}{name}\u{201d} has unsaved changes."),
                        CloseWork::EncounterDraft,
                    ));
                }
            },
            rail: |app, rail| {
                if app.encounters.encounter_dirty() {
                    rail.at(Section::Prep)
                        .push(draft(app.encounters.draft_word(), Encounter));
                }
                if app.encounters.creature_dirty() {
                    rail.at(Section::Prep)
                        .push(draft(encounters::CREATURE_DRAFT, RailAction::Creature));
                }
            },
        },
        Run => Registration {
            settings: &[],
            recover: Campaign(|app, _, d, _| {
                if let Some(run) = app.encounters.run_mut() {
                    run.recover(d);
                }
            }),
            flush: None,
            lock: |app, _| {
                app.encounters
                    .has_run()
                    .then_some((Block::Fight, "Close the fight to change campaigns."))
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                if let Some(run) = app.encounters.run().filter(|run| run.pending_sync()) {
                    let loss = run.sync_loss();
                    let loses = loss.is_some();
                    let saved =
                        run.sync_names(|sync| sync.unconfirmed() && !sync.unsent_only_here());
                    let mut words = loss.unwrap_or_default();
                    if !saved.is_empty() {
                        if loses {
                            words.push(' ');
                        }
                        words.push_str(&format!(
                            "D&D Beyond has not confirmed changes to {}.",
                            saved.join(", ")
                        ));
                    }
                    let actions = run.sync_names(|sync| sync.awaiting_action());
                    if !actions.is_empty() {
                        if !words.is_empty() {
                            words.push(' ');
                        }
                        words.push_str(&format!(
                            "D&D Beyond has not confirmed the sheet action for {}. If you close now, check the sheet before trying again.",
                            actions.join(", ")
                        ));
                    }
                    rows.at(Section::Sync)
                        .push((words, CloseWork::Sync { loses }));
                }
                if let Some(name) = app.encounters.run_not_saved() {
                    rows.at(Section::Run).push((
                        format!("Run \u{201c}{name}\u{201d} could not be saved."),
                        CloseWork::Run,
                    ));
                }
            },
            rail: |_, _| {},
        },
        Party => Registration {
            settings: &[],
            recover: Campaign(|app, _, d, _| app.party.recover(d)),
            flush: None,
            lock: |app, _| {
                if app.party.unconfirmed() && app.recovery.campaign.is_none() {
                    Some((
                        Block::Sheets,
                        "Review your sheet changes in Party before changing campaigns. Splat cannot keep a local copy.",
                    ))
                } else if app.party.reader.inventory.writing() {
                    Some((
                        Block::Inventory,
                        "Wait for D&D Beyond to confirm the inventory change before changing campaigns.",
                    ))
                } else if app.party.sheet_actions().next().is_some() {
                    Some((
                        Block::Action,
                        "Wait for D&D Beyond to confirm the sheet action before changing campaigns.",
                    ))
                } else {
                    app.rests.waiting().then_some((
                        Block::Rest,
                        "Wait for D&D Beyond to answer the rest to change campaigns.",
                    ))
                }
            },
            forms: |app, _, forms| {
                if app.party.by_hand.dirty() {
                    forms.at(Section::Character).push((
                        CloseWork::Character,
                        "Character draft",
                        "Save or discard the character before changing campaigns.",
                    ));
                }
            },
            close: |app, rows| {
                if app.party.by_hand.dirty() {
                    rows.at(Section::Party).push((
                        "A character on the Party page has unsaved changes.".to_owned(),
                        CloseWork::Character,
                    ));
                }
                if app.party.reader.inventory.writing() {
                    rows.at(Section::Party).push(("D&D Beyond has not confirmed the party inventory change. If you close now, check the inventory before trying again.".to_owned(), CloseWork::PartyInventory));
                }
                for name in app.party.sheet_actions() {
                    rows.at(Section::Party).push((
                        format!("D&D Beyond has not confirmed the sheet action for {name}. If you close now, check the sheet before trying again."),
                        CloseWork::PartyAction,
                    ));
                }
                for sheet in app.party.pending_sheets() {
                    rows.at(Section::Party).push((
                        format!(
                            "{} · {}. {}",
                            sheet.name,
                            sheet.values.join(" · "),
                            sheet.advice
                        ),
                        CloseWork::PartySync,
                    ));
                }
            },
            rail: |app, rail| {
                let c = colors();
                if app.party.sync_stopped {
                    rail.at(Section::SheetWarnings)
                        .push((party::SyncStopped::rail(), Some(SyncStopped)));
                }
                if let Some(owner) = app.party.conflicted_sheet() {
                    rail.at(Section::SheetWarnings).push((
                        Status {
                            icon: icons::WARN,
                            word: if app.party.unconfirmed() {
                                splat_party::combat_sync::UNSENT_SHEET_CHANGES
                            } else {
                                "Combat sync conflict"
                            },
                            color: c.sync.conflict,
                        },
                        Some(SyncConflict(owner)),
                    ));
                }
            },
        },
        Screen => Registration::local(Campaign(|_, pages, d, _| pages.screen.recover(d)), &[]),
        Trackers => Registration::local(Campaign(|app, _, d, _| app.trackers.recover(d)), &[]),
    }
}

fn registrations() -> impl Iterator<Item = Registration> {
    Editor::ALL.iter().copied().map(register)
}

impl Splat {
    pub(super) fn collect_drafts(&mut self, pages: &mut pages::States, ctx: &StateContext) {
        let mut recovery = std::mem::take(&mut self.recovery);
        let active = self.campaigns.active_campaign();
        for editor in registrations() {
            match editor.recover {
                Storage::Global(visit) => {
                    if let Some(file) = &mut recovery.global {
                        visit(self, &mut file.drafts);
                    }
                }
                Storage::ActiveOrGlobal(visit) => {
                    if let Some(file) = recovery.campaign.as_mut().or(recovery.global.as_mut()) {
                        visit(self, &mut file.drafts, ctx);
                    }
                }
                Storage::Campaign(visit) => {
                    if let (Some(file), Some(campaign)) = (&mut recovery.campaign, &active)
                        && file.drafts.campaign() == Some(campaign.id)
                    {
                        visit(self, pages, &mut file.drafts, campaign);
                    }
                }
            }
        }
        self.recovery = recovery;
    }

    pub(super) fn flush_for_close(&mut self) {
        let mut writes: Vec<_> = registrations().filter_map(|editor| editor.flush).collect();
        writes.sort_by_key(|(order, _)| *order);
        for (_, flush) in writes {
            flush(self);
        }
    }

    pub(crate) fn pending_forms(&self, switching: bool) -> Vec<Form> {
        let mut forms = Rows::new();
        for editor in registrations() {
            (editor.forms)(self, switching, &mut forms);
        }
        forms.finish()
    }

    pub(crate) fn campaign_lock(&self, switching: bool) -> Option<&'static str> {
        let block = registrations()
            .filter_map(|editor| (editor.lock)(self, switching))
            .min_by_key(|(priority, _)| *priority);
        if let Some((priority, words)) = block
            && priority != Block::Changes
        {
            return Some(words);
        }
        self.pending_forms(switching)
            .into_iter()
            .next()
            .map(|(_, _, reason)| reason)
            .or_else(|| block.map(|(_, words)| words))
    }

    pub(super) fn unsaved_items(&self) -> Lines {
        let mut rows = Rows::new();
        let campaign = self
            .campaigns
            .active_campaign()
            .map_or_else(|| "this campaign".to_owned(), |c| c.name);
        for editor in registrations() {
            (editor.close)(self, &mut rows);
            for &(order, form) in editor.settings {
                if form.unsaved(self) {
                    rows.at(Section::Settings(order))
                        .push((form.close_line(&campaign), CloseWork::Settings(form)));
                }
            }
        }
        // A credential is never part of a settings receipt.
        let credentials = rows.0.remove(&Section::Credentials);
        let mut items = rows.finish();
        self.check_recovery(&mut items);
        items.extend(credentials.into_iter().flatten());
        items
    }

    pub(crate) fn statuses(&self) -> Vec<StatusLine> {
        let mut rail = Rows::new();
        for editor in registrations() {
            (editor.rail)(self, &mut rail);
            for &(order, form) in editor.settings {
                if form.unsaved(self) {
                    rail.at(Section::RailSettings(order)).push(draft(
                        form.draft_word(),
                        RailAction::Resume(CloseWork::Settings(form)),
                    ));
                }
            }
        }
        rail.finish()
    }

    /// The two readers of World notes, with the way back to each one's edit.
    fn world_readers(&self) -> [(&crate::world::Reader, &'static str, ReaderOwner); 2] {
        [
            (&self.world_page.reader, "World", CloseWork::World),
            (&self.lookup.reader, "Lookup", CloseWork::Lookup),
        ]
    }

    /// Resolve names only for an explicit request, never to paint a closed rail link.
    pub(crate) fn world_edits(&self) -> Vec<Edit> {
        let mut edits = Vec::new();
        for (reader, place, owner) in self.world_readers() {
            // A field and the prose can remember different names after a rename.
            // A reader has only one destination for the two edits.
            let mut seen = std::collections::HashSet::new();
            for (id, name) in reader.unsaved_edits() {
                if seen.insert(id) {
                    edits.push(Edit {
                        reader: place,
                        id,
                        name,
                        owner: owner(id),
                    });
                }
            }
        }
        edits
    }

    /// Whether World note `id` has work that is not saved, in either reader: the one answer
    /// for its list row's mark and the reader's title (`world::Reader::unsaved`); the leave
    /// question (`unsaved_items`) names the same sources.
    pub(crate) fn world_note_unsaved(&self, id: uuid::Uuid) -> bool {
        self.world_readers()
            .into_iter()
            .any(|(reader, ..)| reader.unsaved(id))
    }

    /// A World entry form with changes, in World or Lookup.
    pub(crate) fn any_unsaved_edits(&self) -> bool {
        self.world_readers()
            .into_iter()
            .any(|(reader, ..)| reader.has_unsaved_edits())
    }
}

#[test]
fn an_unfinished_template_follows_the_campaign() {
    use crate::fixtures::{Seed, World};
    use sessions::page::CloseWork::NewTemplate;
    let dir = tempfile::tempdir().unwrap();
    let world = World::build(
        dir.path(),
        &dir.path().join("cache"),
        "unfinished-template",
        Seed::Campaign,
    )
    .unwrap();
    let ctx = StateContext::new();
    let open = || {
        let mut app = world.app();
        let campaign = app.campaigns.active_campaign();
        app.sessions
            .poll(&ctx, campaign.as_ref(), &mut app.timeline);
        app.recovery.open(&app.ui_store, campaign.as_ref());
        app
    };
    let mut app = open();
    app.sessions.gv_new_template();
    app.sessions.gv_set_new_template_name("Winter");
    assert_eq!(
        app.blocked_switch(),
        Some("Finish the new template before changing campaigns."),
        "the switch explains the unfinished template"
    );
    assert!(
        matches!(
            app.pending_forms(true).as_slice(),
            [(CloseWork::Session(NewTemplate), "Template draft", _)]
        ),
        "the rail links to the template"
    );
    assert!(
        matches!(
            app.close_plan(),
            Some(ClosePlan { lines, keep:Some(CloseWork::Session(NewTemplate)), .. })
                if lines == ["The new template is not made yet."]
        ),
        "close names the unfinished template"
    );
    app.collect_drafts(&mut pages::States::default(), &ctx);
    app.recovery.campaign.as_mut().unwrap().save(None);
    assert!(
        app.close_plan().is_none(),
        "a local copy clears the close warning"
    );
    let mut reopened = open();
    reopened.collect_drafts(&mut pages::States::default(), &ctx);
    assert_eq!(
        reopened.sessions.gv_new_template_name(),
        Some("Winter"),
        "restore the unfinished template"
    );
}
