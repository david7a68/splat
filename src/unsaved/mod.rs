//! Each editor provides its checkpoint and the decisions that depend on its work.
//! Each editor restores and checkpoints its work against the same baseline.
#![deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]

mod close;
mod settings;

use crate::gui::{SplatRoot, pages};
use crate::{
    CampaignTab, Page, PageTab, SettingsTab, Splat, StateContext,
    design::{Status, colors, icons},
    encounters, party, sessions, timeline, world,
};
pub(crate) use close::{ClosePlan, CloseReview, Keep, Save, resume};
pub(crate) use close::{resume_campaign_repair, resume_repair};
pub(crate) use settings::SettingsForm;
use splat_campaign::campaign::Campaign;

use crate::sessions::page::CloseWork as Session;
use crate::world::texts::Place;
use Protection::{Backup, Decision, Draft};
use close::Protection;
use close::{Effect, Write};
use splat_content::recovery::key;
use std::collections::BTreeMap;

macro_rules! editors {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Editor { $($name),* }
        impl Editor {
            const ALL: &[Self] = &[$(Self::$name),*];
        }
    }
}

editors! {
    Campaigns, Recording, Library, Copy, Sessions, Timeline, World, Threads, Lookup,
    NoteLinks, Packages, RunSettings, Encounters, Run, Party, Screen, Trackers,
}

pub(crate) use close::CloseWork;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    Plain,
    Page(Page),
    Settings(SettingsForm),
    CampaignRepair,
    WorldRepair,
    WorldNpc,
    LookupNpc,
    SessionForm(Option<uuid::Uuid>),
}

pub(crate) struct Edit {
    pub(crate) reader: &'static str,
    pub(crate) id: uuid::Uuid,
    pub(crate) name: String,
    pub(crate) owner: CloseWork,
}
#[derive(Debug)]
struct Reader {
    source: fn(&Splat) -> &world::Reader,
    name: &'static str,
    place: Place,
    key: &'static str,
    open: fn(&mut SplatRoot, uuid::Uuid),
}

impl PartialEq for Reader {
    fn eq(&self, other: &Self) -> bool {
        self.place == other.place
    }
}
impl Eq for Reader {}

impl Reader {
    fn destination(&'static self, id: uuid::Uuid) -> CloseWork {
        let open = self.open;
        CloseWork::new(self.name, Protection::Reader(self, id), move |root| {
            open(root, id)
        })
    }
}

/// The action belongs to the owner that supplied a rail line. Its displayed
/// words can change without redirecting a click to another draft.
#[derive(Clone)]
pub(super) enum RailAction {
    Form(CloseWork),
    Sheet,
    Readers(Option<CloseWork>),
    Resume(CloseWork),
    Encounter,
    Creature,
    SyncStopped,
    SyncConflict(party::SheetOwner),
}

const LIBRARY_DRAFT: &str = "Library draft";
const WORLD_DRAFT: &str = "World draft";
const WORLD_REPAIR_DRAFT: &str = "World repair draft";
const CAMPAIGN_DRAFT: &str = "Package selections draft";

type Lines = Vec<(String, CloseWork)>;
type Form = (CloseWork, &'static str, &'static str);
type StatusLine = (Status<'static>, Option<RailAction>);

// Expand each visit at the field borrow. The adapter cannot read or replace
// recovery while it holds the draft file.
macro_rules! checkpoint {
    (Global(|$app:ident, $d:ident| $visit:expr)) => {
        |$app, _, _, _| {
            if let Some(file) = &mut $app.recovery.global {
                let $d = &mut file.drafts;
                $visit
            }
        }
    };
    (ActiveOrGlobal(|$app:ident, $d:ident, $ctx:tt| $visit:expr)) => {
        |$app, _, $ctx, _| {
            if let Some(file) = $app
                .recovery
                .campaign
                .as_mut()
                .or($app.recovery.global.as_mut())
            {
                let $d = &mut file.drafts;
                $visit
            }
        }
    };
    (Campaign(|$app:tt, $pages:tt, $d:ident, $active:tt| $visit:expr)) => {
        |$app, $pages, _, active| {
            if let (Some(file), Some(campaign)) = (&mut $app.recovery.campaign, active)
                && file.drafts.campaign() == Some(campaign.id)
            {
                let $active = campaign;
                let $d = &mut file.drafts;
                $visit
            }
        }
    };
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
enum Close {
    Source,
    Settings(SettingsForm),
    CampaignRepair,
    Repairs,
    Cards,
    Edits,
    Prep,
    Sync,
    Party,
    Run,
    Sessions,
    Timeline,
    Jobs,
    AddCampaign,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rail {
    Forms,
    Sheet,
    Readers,
    Source,
    CampaignRepair,
    Repairs,
    Cards,
    Prep,
    Settings(SettingsForm),
    Warnings,
    SheetWarnings,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Forms {
    Sessions,
    Character,
    Library,
}

struct Rows<K, T>(BTreeMap<K, Vec<T>>);

impl<K: Ord, T> Rows<K, T> {
    fn new() -> Self {
        Self(BTreeMap::new())
    }
    fn at(&mut self, section: K) -> &mut Vec<T> {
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

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Flush {
    Sessions,
    World,
    Timeline,
}

pub(crate) enum FileAction {
    Resume(CloseWork),
    Open(Page),
}
pub(crate) struct FileLink {
    pub id: &'static str,
    pub status: Status<'static>,
    pub hint: String,
    pub action: FileAction,
}
type FlushAction = (Flush, fn(&mut Splat));

struct Registration {
    files: Option<fn(&Splat) -> Vec<FileLink>>,
    switch: Option<fn(&Splat) -> Lines>,
    recover: fn(&mut Splat, &mut pages::States, &StateContext, Option<&Campaign>),
    flush: Option<FlushAction>,
    lock: fn(&Splat, bool) -> Lock,
    forms: fn(&Splat, bool, &mut Rows<Forms, Form>),
    close: fn(&Splat, &mut Rows<Close, (String, CloseWork)>),
    rail: fn(&Splat, &mut Rows<Rail, StatusLine>),
    reader: Option<&'static Reader>,
}

fn register(editor: Editor) -> Registration {
    use Editor::*;
    use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};

    match editor {
        Campaigns => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Global(|app, d| app.campaigns.recover(d, &app.dndbeyond))),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |app, rows| {
                if let Some(file) = &app.recovery.global
                    && file.failure().is_some()
                    && file.drafts.changed()
                    && file.drafts.is_open(key::CAMPAIGN_ADD)
                {
                    rows.at(Close::AddCampaign).push((
                        "The new campaign name or folder is not saved.".to_owned(),
                        add_campaign(),
                    ));
                }
            },
            rail: |_, _| {},
        },
        Recording => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Global(|app, d| app.processing.recover(d))),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |app, rows| {
                // Credentials never go into the local copy.
                if let Some(words) = app.processing.key_close_warning() {
                    rows.at(Close::Settings(SettingsForm::Recording)).push((
                        words,
                        SettingsForm::Recording.destination(Protection::Credential),
                    ));
                }
            },
            rail: |_, _| {},
        },
        Library => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(ActiveOrGlobal(|app, d, _| app
                .library
                .recover(d, &app.campaigns))),
            flush: None,
            lock: |app, _| changes(app.library.dirty()),
            forms: |app, _, forms| {
                if app.library.package_draft() {
                    forms.at(Forms::Library).push((
                        CloseWork::new("Library", Draft(key::LIBRARY_FORMS), |root| {
                            root.app.page = Page::Library;
                            if !root.app.library.forms().0 {
                                root.app.library.toggle_package_form();
                            }
                        }),
                        "Package draft",
                        "Finish the package form before changing campaigns.",
                    ));
                }
                if app.library.entry_draft() {
                    forms.at(Forms::Library).push((
                        CloseWork::new("Library", Draft(key::LIBRARY_FORMS), |root| {
                            root.app.page = Page::Library;
                            root.app.library.open_new_entry();
                        }),
                        "Entry draft",
                        "Finish the new entry before changing campaigns.",
                    ));
                }
            },
            close: |app, rows| {
                if let Some((name, owner)) = app.library.draft_place() {
                    rows.at(Close::Source).push((
                        format!("\u{201c}{name}\u{201d} in {owner} has unsaved changes."),
                        library(),
                    ));
                }
            },
            rail: |app, rail| {
                if app.library.dirty() {
                    rail.at(Rail::Source)
                        .push(draft(LIBRARY_DRAFT, Resume(library())));
                }
            },
        },
        Copy => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(ActiveOrGlobal(|app, d, ctx| {
                app.copy_drafts
                    .recover(&mut app.copy_dialog, d, &app.campaigns, ctx)
            })),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |_, _| {},
            rail: |_, _| {},
        },
        Sessions => Registration {
            files: Some(|app| {
                app.sessions
                    .attention_files()
                    .map(|(owner, status, word, hint)| FileLink {
                        id: if matches!(owner, Session::Template) {
                            "rail-lost-template"
                        } else {
                            "rail-lost-Session"
                        },
                        status: Status { word, ..status },
                        hint: format!("{hint}. Open it in Session."),
                        action: FileAction::Resume(session(owner)),
                    })
                    .collect()
            }),
            switch: Some(|app| {
                app.sessions
                    .edited_files()
                    .filter(|(_, draft)| draft.unsaved())
                    .map(|(owner, draft)| {
                        let kind = if matches!(owner, Session::Template) {
                            "Template"
                        } else {
                            "Notes"
                        };
                        let file = draft.path.file_stem().unwrap_or_default().to_string_lossy();
                        (format!("{kind} · {file}"), session(owner))
                    })
                    .collect()
            }),
            reader: None,
            recover: checkpoint!(Campaign(|app, pages, d, _| {
                app.sessions.recover(d);
                pages.canvas.recover(d);
            })),
            flush: Some((Flush::Sessions, |app| app.sessions.flush())),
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
                    changes(switching && app.sessions.holds_files())
                }
            },
            forms: |app, switching, forms| {
                if !switching {
                    return;
                }
                use sessions::page::{CampaignForm, CloseWork as Session};
                forms
                    .at(Forms::Sessions)
                    .extend(app.sessions.campaign_forms().map(|form| {
                        let (target, word, reason) = match form {
                            CampaignForm::Session(owner) => (
                                Session::Form(owner),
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
                        (session(target), word, reason)
                    }));
            },
            close: |app, rows| {
                rows.at(Close::Sessions).extend(
                    app.sessions
                        .close_items()
                        .into_iter()
                        .map(|(line, work, remedy)| (line, session(work).remedy(remedy))),
                );
                if app.sessions.recording() {
                    rows.at(Close::Jobs).push((
                        "Closing stops the recording. What is recorded so far is kept.".to_owned(),
                        CloseWork::stay(Effect::Job),
                    ));
                }
                if app.sessions.processing() {
                    rows.at(Close::Jobs).push((
                        "Closing stops processing. What is done is kept. Continue processing goes on from there.".to_owned(),
                        CloseWork::stay(Effect::Job),
                    ));
                }
            },
            rail: |app, rail| {
                let c = colors();
                if app.sessions.folder_missing() {
                    rail.at(Rail::Warnings).push((
                        Status {
                            icon: icons::WARN,
                            word: "Session folder not found",
                            color: c.result.warning,
                        },
                        Some(Resume(CloseWork::page(Page::Sessions, Decision))),
                    ));
                }
            },
        },
        Timeline => Registration {
            files: Some(|app| {
                app.timeline
                    .attention_status()
                    .map(|status| FileLink {
                        id: "rail-lost-Timeline",
                        hint: format!("{}. Open Timeline to review the file.", status.word),
                        status: Status {
                            word: app.timeline.rail_word(),
                            ..status
                        },
                        action: FileAction::Open(Page::Timeline),
                    })
                    .into_iter()
                    .collect()
            }),
            switch: Some(|app| {
                (app.timeline.unsaved() || app.timeline.not_saved())
                    .then(|| ("Timeline".to_owned(), timeline_file()))
                    .into_iter()
                    .collect()
            }),
            reader: None,
            recover: checkpoint!(Campaign(|app, _, d, _| app.timeline.recover(d))),
            flush: Some((Flush::Timeline, |app| {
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
                    rows.at(Close::Timeline)
                        .push(("The timeline is not saved.".to_owned(), timeline_file()));
                }
            },
            rail: |app, rail| {
                let c = colors();
                if app.timeline.unreadable().is_some() {
                    rail.at(Rail::Warnings).push((
                        Status {
                            icon: icons::ERROR,
                            word: "Timeline not readable",
                            color: c.document.invalid,
                        },
                        Some(Resume(timeline_file())),
                    ));
                }
                let filing = app
                    .run_fact
                    .as_ref()
                    .is_some_and(|fact| !matches!(fact.state, timeline::RunState::Ended(_)));
                if filing && app.old_session {
                    rail.at(Rail::Warnings).push((
                        sessions::page::NotTonight::rail(),
                        Some(Resume(CloseWork::page(Page::Sessions, Decision))),
                    ));
                }
            },
        },
        World => Registration {
            files: None,
            switch: None,
            reader: Some(&Reader {
                source: |app| &app.world_page.reader,
                name: "World",
                place: Place::World,
                key: key::WORLD_READER,
                open: |root, id| {
                    root.app.page = Page::World;
                    root.app.world_page.press_note(id);
                },
            }),
            recover: checkpoint!(Campaign(|app, _, d, active| {
                app.world_page
                    .recover(d, active, app.lookup.index().as_deref())
            })),
            flush: Some((Flush::World, |app| {
                app.world_notes.texts().flush_for_close()
            })),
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
                    rows.at(Close::Repairs).push((
                        "A World note repair has unsaved changes.".into(),
                        world_repair(),
                    ));
                }
                if let Some(name) = app.world_page.held_npc() {
                    rows.at(Close::Cards).push((
                        format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                        world_npc(),
                    ));
                }

                for Edit { name, owner, .. } in app.world_edits() {
                    rows.at(Close::Edits).push((
                        format!("Edits to \u{201c}{name}\u{201d} are not saved."),
                        owner,
                    ));
                }
            },
            rail: |app, rail| {
                if app.world_page.dirty() {
                    rail.at(Rail::Repairs)
                        .push(draft(WORLD_REPAIR_DRAFT, Resume(world_repair())));
                }
                if app.world_page.has_generated() {
                    rail.at(Rail::Cards)
                        .push(draft(world::page::UNSAVED_NPC, Resume(world_npc())));
                }
            },
        },
        Threads => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, pages, d, active| pages
                .world
                .recover_threads(d, active.id))),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |_, _| {},
            rail: |_, _| {},
        },
        Lookup => Registration {
            files: None,
            switch: None,
            reader: Some(&Reader {
                source: |app| &app.lookup.reader,
                name: "Lookup",
                place: Place::Lookup,
                key: key::LOOKUP_READER,
                open: |root, id| root.app.open_in_lookup(id),
            }),
            recover: checkpoint!(Campaign(|app, _, d, _| app.lookup.recover(d))),
            flush: None,
            lock: |app, _| {
                changes(
                    app.lookup.generated_name().is_some() || app.lookup.reader.has_unsaved_edits(),
                )
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                if let Some(name) = app.lookup.generated_name() {
                    rows.at(Close::Cards).push((
                        format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                        lookup_npc(),
                    ));
                }
            },
            rail: |app, rail| {
                if app.lookup.generated_name().is_some() {
                    rail.at(Rail::Cards)
                        .push(draft(world::page::UNSAVED_NPC, Resume(lookup_npc())));
                }
            },
        },
        NoteLinks => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, pages, d, _| pages.editor_drafts.recover(d))),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |_, _| {},
            rail: |_, _| {},
        },
        Packages => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, _, d, _| app.campaign_content.recover(d))),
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
                    rows.at(Close::CampaignRepair).push((
                        format!("The repair of {path} has unsaved changes."),
                        campaign_repair(),
                    ));
                }
            },
            rail: |app, rail| {
                if app.campaign_content.dirty_repairs().next().is_some() {
                    rail.at(Rail::CampaignRepair)
                        .push(draft("Repair drafts", Resume(campaign_repair())));
                }
            },
        },
        RunSettings => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, _, d, _| app.encounters.recover_settings(d))),
            flush: None,
            lock: |app, switching| {
                changes(
                    switching
                        && (app.encounters.settings_unsaved()
                            || app.encounters.edited_folder().is_some()),
                )
            },
            forms: |_, _, _| {},
            close: |_, _| {},
            rail: |_, _| {},
        },
        Encounters => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, pages, d, _| pages
                .encounters
                .recover(&mut app.encounters, d))),
            flush: None,
            lock: |app, switching| {
                changes(app.encounters.draft_dirty() || switching && app.encounters.has_staged())
            },
            forms: |_, _, _| {},
            close: |app, rows| {
                let name = app.encounters.draft_name().unwrap_or_default();
                if app.encounters.encounter_dirty() {
                    rows.at(Close::Prep).push((
                        format!(
                            "{} \u{201c}{name}\u{201d} has unsaved changes.",
                            app.encounters.draft_kind()
                        ),
                        encounter(),
                    ));
                }
                if app.encounters.creature_dirty() {
                    rows.at(Close::Prep).push((
                        format!("A creature in \u{201c}{name}\u{201d} has unsaved changes."),
                        encounter(),
                    ));
                }
            },
            rail: |app, rail| {
                if app.encounters.encounter_dirty() {
                    rail.at(Rail::Prep)
                        .push(draft(app.encounters.draft_word(), Encounter));
                }
                if app.encounters.creature_dirty() {
                    rail.at(Rail::Prep)
                        .push(draft(encounters::CREATURE_DRAFT, RailAction::Creature));
                }
            },
        },
        Run => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, _, d, _| {
                if let Some(run) = app.encounters.run_mut() {
                    run.recover(d);
                }
            })),
            flush: None,
            lock: |app, _| {
                app.encounters.run().map(|run| {
                    let reason = if run.state().phase == crate::encounter_run::Phase::Running {
                        crate::campaigns::PAUSE_TO_SWITCH
                    } else {
                        crate::campaigns::CLOSE_TO_SWITCH
                    };
                    (Block::Fight, reason)
                })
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
                    rows.at(Close::Sync).push((
                        words,
                        CloseWork::page(Page::Run, Decision).effect(Effect::Sync { loses }),
                    ));
                }
                if let Some(name) = app.encounters.run_not_saved() {
                    let mut words = format!("Run \u{201c}{name}\u{201d} could not be saved.");
                    if let Some(problem) = app.encounters.run().and_then(|run| run.save_problem()) {
                        words.push(' ');
                        words.push_str(&problem);
                    }
                    rows.at(Close::Run).push((
                        words,
                        CloseWork::page(Page::Run, Decision).effect(Effect::Copy),
                    ));
                }
            },
            rail: |_, _| {},
        },
        Party => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, _, d, _| app.party.recover(d))),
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
                    forms.at(Forms::Character).push((
                        character(),
                        "Character draft",
                        "Save or discard the character before changing campaigns.",
                    ));
                }
            },
            close: |app, rows| {
                if app.party.by_hand.dirty() {
                    rows.at(Close::Party).push((
                        "A character on the Party page has unsaved changes.".to_owned(),
                        character(),
                    ));
                }
                if app.party.reader.inventory.writing() {
                    rows.at(Close::Party).push(("D&D Beyond has not confirmed the party inventory change. If you close now, check the inventory before trying again.".to_owned(), inventory()));
                }
                for name in app.party.sheet_actions() {
                    rows.at(Close::Party).push((
                        format!("D&D Beyond has not confirmed the sheet action for {name}. If you close now, check the sheet before trying again."),
                        sheet_action(),
                    ));
                }
                for sheet in app.party.pending_sheets() {
                    rows.at(Close::Party).push((
                        format!("{} · {}.", sheet.name, sheet.values.join(" · ")),
                        review_sheet().remedy(Some(sheet.advice.to_owned())),
                    ));
                }
            },
            rail: |app, rail| {
                let c = colors();
                if !app.party.connected() && !app.party.sync_stopped && app.party.unconfirmed() {
                    rail.at(Rail::Sheet).push(draft(
                        splat_party::combat_sync::UNSENT_SHEET_CHANGES,
                        RailAction::Sheet,
                    ));
                }
                if app.party.sync_stopped {
                    rail.at(Rail::SheetWarnings)
                        .push((party::SyncStopped::rail(), Some(SyncStopped)));
                }
                if let Some(owner) = app.party.conflicted_sheet() {
                    rail.at(Rail::SheetWarnings).push((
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
        Screen => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, pages, d, _| pages.screen.recover(d))),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |_, _| {},
            rail: |_, _| {},
        },
        Trackers => Registration {
            files: None,
            switch: None,
            reader: None,
            recover: checkpoint!(Campaign(|app, _, d, _| app.trackers.recover(d))),
            flush: None,
            lock: |_, _| None,
            forms: |_, _, _| {},
            close: |_, _| {},
            rail: |_, _| {},
        },
    }
}

fn timeline_file() -> CloseWork {
    CloseWork::page(
        Page::Timeline,
        Backup(splat_content::recovery::Backup::Timeline),
    )
}

pub(crate) fn recording_settings() -> CloseWork {
    SettingsForm::Recording.destination(Draft(key::RECORDING))
}

pub(crate) fn add_campaign() -> CloseWork {
    CloseWork::new(
        "Add campaign in Settings",
        Draft(key::CAMPAIGN_ADD),
        |root| {
            root.app.campaigns.focus_add();
            root.app.settings_tab = SettingsTab::Account;
            root.app.page = Page::Settings;
        },
    )
}

fn library() -> CloseWork {
    let mut work = CloseWork::new("Library", Draft(key::LIBRARY_SOURCE), |root| {
        root.app.page = Page::Library;
        root.app.library.refocus_draft();
    });
    work.write = Some(Write {
        offered: std::rc::Rc::new(|app| app.library.can_save_and_close()),
        editor: Editor::Library,
        details: false,
        save: |app, _, _| app.library.save_for_close(),
    });
    work
}

pub(crate) fn session(item: Session) -> CloseWork {
    let protection = match item {
        Session::Form(_) => Draft(key::SESSION_FORM),
        Session::NewTemplate => Draft(key::SESSION_TEMPLATE),
        Session::Scene => Draft(key::SESSION_SCENES),
        Session::Note => Backup(splat_content::recovery::Backup::Session),
        Session::Template => Backup(splat_content::recovery::Backup::Template),
    };
    let mut work = CloseWork::new(Page::Sessions.name(), protection, move |root| {
        root.app.page = Page::Sessions;
        root.app.sessions.keep_editing(item);
        root.pages.sessions.focus_template = root.app.sessions.gv_templates_shown();
    });
    if let Session::Form(owner) = item {
        work.link = Link::SessionForm(owner);
    }
    work.write = Some(Write {
        offered: std::rc::Rc::new(move |app| app.sessions.can_save_on_close(item)),
        editor: Editor::Sessions,
        details: matches!(item, Session::Form(_)),
        save: |app, details, receipts| {
            let pending: Vec<_> = app
                .sessions
                .edited_files()
                .filter(|(_, draft)| draft.unsaved())
                .map(|(_, draft)| draft.path.clone())
                .collect();
            let saved = app.sessions.save_for_close(details);
            for (_, draft) in app.sessions.edited_files() {
                if !draft.unsaved() && pending.contains(&draft.path) {
                    receipts.push(
                        draft
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
            saved
        },
    });
    work
}

fn campaign_repair() -> CloseWork {
    CloseWork::new(Page::Campaign.name(), Draft(key::PACKAGE_REPAIRS), |root| {
        let path = root
            .app
            .campaign_content
            .dirty_repairs()
            .next()
            .map(str::to_owned);
        if let Some(path) = path {
            resume_campaign_repair(root, &path);
        }
    })
    .link(Link::CampaignRepair)
}

fn world_repair() -> CloseWork {
    CloseWork::new(Page::World.name(), Draft(key::WORLD_REPAIRS), |root| {
        let path = root
            .app
            .world_page
            .dirty_repairs()
            .next()
            .map(str::to_owned);
        if let Some(path) = path {
            resume_repair(root, &path);
        }
    })
    .link(Link::WorldRepair)
}

pub(crate) fn world_npc() -> CloseWork {
    CloseWork::new(Page::World.name(), Draft(key::WORLD_NPC), |root| {
        root.app.page = Page::World;
        root.app.world_page.open_held();
    })
    .link(Link::WorldNpc)
}

pub(crate) fn lookup_npc() -> CloseWork {
    CloseWork::new("Lookup", Draft(key::LOOKUP_NPC), |root| {
        root.app.notes_give_way();
        root.app.lookup.show_generated();
    })
    .link(Link::LookupNpc)
}

fn encounter() -> CloseWork {
    CloseWork::new(Page::Encounters.name(), Draft(key::ENCOUNTERS), |root| {
        root.app.page = Page::Encounters;
        root.app.encounters.refocus_draft();
    })
}

fn character() -> CloseWork {
    CloseWork::page(Page::Party, Draft(key::PARTY_CHARACTER))
}
fn inventory() -> CloseWork {
    CloseWork::page(Page::Party, Decision).effect(Effect::Inventory)
}
fn sheet_action() -> CloseWork {
    CloseWork::page(Page::Party, Decision).effect(Effect::Action)
}
fn review_sheet() -> CloseWork {
    CloseWork::new(Page::Party.name(), Decision, pages::party::review_changes).effect(Effect::Sheet)
}

fn world_readers() -> impl Iterator<Item = &'static Reader> {
    registrations().filter_map(|editor| editor.reader)
}

fn registrations() -> impl Iterator<Item = Registration> {
    Editor::ALL.iter().copied().map(register)
}

fn flushes() -> Vec<FlushAction> {
    let mut writes: Vec<_> = registrations().filter_map(|editor| editor.flush).collect();
    writes.sort_by(|a, b| a.0.cmp(&b.0));
    writes
}

impl Splat {
    pub(crate) fn collect_drafts(&mut self, pages: &mut pages::States, ctx: &StateContext) {
        let active = self.campaigns.active_campaign();
        for editor in registrations() {
            (editor.recover)(self, pages, ctx, active.as_ref());
        }
    }

    pub(crate) fn flush_for_close(&mut self) {
        for (_, flush) in flushes() {
            flush(self);
        }
    }

    fn pending_forms(&self, switching: bool) -> Vec<Form> {
        let mut forms = Rows::new();
        for editor in registrations() {
            (editor.forms)(self, switching, &mut forms);
        }
        forms.finish()
    }

    pub(crate) fn library_forms(&self) -> Lines {
        let mut forms = Rows::new();
        (register(Editor::Library).forms)(self, true, &mut forms);
        forms
            .finish()
            .into_iter()
            .map(|(work, label, _)| (label.to_owned(), work))
            .collect()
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
            .find(|(work, _, _)| !switching || !work.parked(self))
            .map(|(_, _, reason)| reason)
            .or_else(|| block.map(|(_, words)| words))
    }

    fn close_rows(&self) -> Rows<Close, (String, CloseWork)> {
        let mut rows = Rows::new();
        let campaign = self
            .campaigns
            .active_campaign()
            .map_or_else(|| "this campaign".to_owned(), |c| c.name);
        for editor in registrations() {
            (editor.close)(self, &mut rows);
        }
        for form in SettingsForm::all().filter(|form| form.unsaved(self)) {
            if let Some(line) = form.close_line(self, &campaign) {
                rows.at(Close::Settings(form))
                    .push((line, form.destination(Draft(form.key()))));
            }
        }
        rows
    }

    pub(crate) fn statuses(&self) -> Vec<StatusLine> {
        let mut rail = Rows::new();
        for editor in registrations() {
            (editor.rail)(self, &mut rail);
        }
        for form in SettingsForm::all().filter(|form| form.unsaved(self)) {
            rail.at(Rail::Settings(form)).push(draft(
                form.draft_word(),
                RailAction::Resume(form.destination(Draft(form.key()))),
            ));
        }
        let mut first = None;
        let many = world_readers().any(|reader| {
            (reader.source)(self).any_edit_in_reader(reader.place, |id, _| {
                let work = reader.destination(id);
                *first.get_or_insert_with(|| work.clone()) != work
            })
        });
        if let Some(work) = first {
            rail.at(Rail::Readers).push(draft(
                WORLD_DRAFT,
                RailAction::Readers((!many).then_some(work)),
            ));
        }
        for (owner, word, _) in self.pending_forms(true) {
            rail.at(Rail::Forms)
                .push(draft(word, RailAction::Form(owner)));
        }
        rail.finish()
    }

    /// Resolve names only for an explicit request, never to paint a closed rail link.
    pub(crate) fn world_edits(&self) -> Vec<Edit> {
        let mut edits = Vec::new();
        for reader in world_readers() {
            // A field and the prose can remember different names after a rename.
            // A reader has only one destination for the two edits.
            let mut seen = std::collections::HashSet::new();
            for (id, name) in (reader.source)(self).unsaved_edits_in(reader.place) {
                if seen.insert(id) {
                    edits.push(Edit {
                        reader: reader.name,
                        id,
                        name,
                        owner: reader.destination(id),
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
        world_readers().any(|reader| (reader.source)(self).unsaved_in(id, reader.place))
    }

    pub(crate) fn file_links(&self) -> impl Iterator<Item = FileLink> {
        registrations()
            .filter_map(|editor| editor.files)
            .flat_map(|files| files(self))
    }

    pub(crate) fn switch_files(&self) -> impl Iterator<Item = (String, CloseWork)> {
        registrations()
            .filter_map(|editor| editor.switch)
            .flat_map(|files| files(self))
    }
}

#[cfg(test)]
mod tests;
