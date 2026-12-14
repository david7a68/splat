//! Unsaved work, its local copy and the way back to its editor.
mod close;
mod links;
pub(super) use links::{draft_links, file_links, follow_status, switch_drafts};
mod settings;

use super::{SplatRoot, pages};
use crate::{
    PageTab,CampaignTab, Page, SettingsTab, Splat,
    design::{Status, colors, icons},
    encounters, party, sessions, timeline, world,
};
pub(super) use close::{resume, resume_campaign_repair, resume_repair};
pub(crate) use settings::{SettingsForm};
use splat_content::recovery::key;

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

impl Splat {
    /// An unsent form, its name in the rail and its switcher's reason. The rail
    /// links to every owner even while a different one blocks the switch.
    pub(crate) fn pending_forms(&self) -> impl Iterator<Item = (CloseWork, &'static str, &'static str)> {
        use sessions::page::CloseWork as Session;
        self.sessions
            .campaign_forms()
            .map(|form| {
                let (word, reason) = match form {
                    Session::Form => (
                        "Session draft",
                        "Finish the session details before changing campaigns.",
                    ),
                    Session::NewTemplate => (
                        "Template draft",
                        "Finish the new template before changing campaigns.",
                    ),
                    Session::Scene => (
                        "Scene draft",
                        "Finish the new scene before changing campaigns.",
                    ),
                    Session::Note | Session::Template => {
                        unreachable!("only forms block the switch")
                    }
                };
                (CloseWork::Session(form), word, reason)
            })
            .chain(
                [
                    self.party.by_hand.dirty().then_some((
                        CloseWork::Character,
                        "Character draft",
                        "Save or discard the character before changing campaigns.",
                    )),
                    self.library.package_draft().then_some((
                        CloseWork::Packages,
                        "Package draft",
                        "Finish the package form before changing campaigns.",
                    )),
                    self.library.entry_draft().then_some((
                        CloseWork::Entry,
                        "Entry draft",
                        "Finish the new entry before changing campaigns.",
                    )),
                ]
                .into_iter()
                .flatten(),
            )
    }

    pub(crate) fn campaign_lock(&self, switching: bool) -> Option<&'static str> {
        if self.encounters.has_run() {
            Some("Close the fight to change campaigns.")
        } else if self.sessions.recording() {
            Some("Stop the recording to change campaigns.")
        } else if self.sessions.processing() {
            Some("Wait for processing to finish, or cancel it, to change campaigns.")
        } else if self.campaign_content.applying() {
            Some("Wait until Apply has finished.")
        } else if self.party.unconfirmed() && self.recovery.campaign.is_none() {
            Some(
                "Review your sheet changes in Party before changing campaigns. Splat cannot keep a local copy.",
            )
        } else if self.party.reader.inventory.writing() {
            Some("Wait for D&D Beyond to confirm the inventory change before changing campaigns.")
        } else if self.party.sheet_actions().next().is_some() {
            Some("Wait for D&D Beyond to confirm the sheet action before changing campaigns.")
        } else if self.rests.waiting() {
            // Its answer holds a sheet of this campaign's party, for this campaign's folder.
            Some("Wait for D&D Beyond to answer the rest to change campaigns.")
        } else if self.sessions.busy_with_edit() {
            Some("Resolve the unsaved session file to change campaigns.")
        } else if self.timeline.not_saved() {
            Some("Resolve the unsaved Timeline file to change campaigns.")
        } else if let Some((_, _, reason)) = self
            .pending_forms()
            .find(|(owner, ..)| switching || !matches!(owner, CloseWork::Session(_)))
        {
            Some(reason)
        } else if self.world_page.dirty()
            || self.world_page.has_generated()
            || self.lookup.generated_name().is_some()
            || self.any_unsaved_edits()
            || self.campaign_content.dirty()
            || self.library.dirty()
            || if switching {
                self.encounters.dirty() || self.sessions.holds_campaign() || self.timeline.unsaved()
            } else {
                self.encounters.draft_dirty()
            }
        {
            Some("Save or discard your changes to change campaigns.")
        } else {
            None
        }
    }

    /// A World entry form with changes, in World or Lookup.
    pub(crate) fn any_unsaved_edits(&self) -> bool {
        self.world_page.reader.has_unsaved_edits() || self.lookup.reader.has_unsaved_edits()
    }

    /// Everything closing the app would lose, by name, with the page (and tab) where it can be
    /// kept.
    pub(crate) fn unsaved_items(&self) -> Vec<(String, CloseWork)> {
        let campaign = self
            .campaigns
            .active_campaign()
            .map_or_else(|| "this campaign".to_owned(), |c| c.name);
        let mut items = Vec::new();
        if let Some((name, owner)) = self.library.draft_place() {
            items.push((
                format!("\u{201c}{name}\u{201d} in {owner} has unsaved changes."),
                CloseWork::Library,
            ));
        }
        for form in SettingsForm::ALL {
            // A key cannot be recovered. Keep editing reveals it even when
            // this tab also has a recoverable settings draft.
            let has_draft = match form {
                SettingsForm::Recording => {
                    if let Some(words) = self.processing.key_close_warning() {
                        items.push((words, CloseWork::RecordingKey));
                    }
                    self.processing.settings_draft()
                }
                _ => form.unsaved(self),
            };
            if has_draft {
                items.push((form.close_line(&campaign), CloseWork::Settings(form)));
            }
        }
        if let Some(path) = self.campaign_content.dirty_repairs().next() {
            items.push((
                format!("The repair of {path} has unsaved changes."),
                CloseWork::CampaignRepair,
            ));
        }
        if self.world_page.dirty() {
            items.push((
                "A World note repair has unsaved changes.".into(),
                CloseWork::WorldRepair,
            ));
        }
        if let Some(name) = self.world_page.held_npc() {
            items.push((
                format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                CloseWork::WorldNpc,
            ));
        }
        // An NPC that Lookup rolled and holds; Lookup opens beside any page.
        if let Some(name) = self.lookup.generated_name() {
            items.push((
                format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                CloseWork::LookupNpc,
            ));
        }
        for (name, owner) in self.world_edits() {
            items.push((
                format!("Edits to \u{201c}{name}\u{201d} are not saved."),
                owner,
            ));
        }
        let name = self.encounters.draft_name().unwrap_or_default();
        if self.encounters.encounter_dirty() {
            items.push((
                format!(
                    "{} \u{201c}{name}\u{201d} has unsaved changes.",
                    self.encounters.draft_kind()
                ),
                CloseWork::EncounterDraft,
            ));
        }
        if self.encounters.creature_dirty() {
            items.push((
                format!("A creature in \u{201c}{name}\u{201d} has unsaved changes."),
                CloseWork::EncounterDraft,
            ));
        }
        if let Some(run) = self.encounters.run().filter(|run| run.pending_sync()) {
            let loss = run.sync_loss();
            let loses = loss.is_some();
            let saved = run.sync_names(|sync| sync.unconfirmed() && !sync.unsent_only_here());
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
            items.push((words, CloseWork::Sync { loses }));
        }
        if self.party.by_hand.dirty() {
            items.push((
                "A character on the Party page has unsaved changes.".to_owned(),
                CloseWork::Character,
            ));
        }
        if self.party.reader.inventory.writing() {
            items.push(("D&D Beyond has not confirmed the party inventory change. If you close now, check the inventory before trying again.".to_owned(), CloseWork::PartyInventory));
        }
        for name in self.party.sheet_actions() {
            items.push((
                format!("D&D Beyond has not confirmed the sheet action for {name}. If you close now, check the sheet before trying again."),
                CloseWork::PartyAction,
            ));
        }
        for sheet in self.party.pending_sheets() {
            items.push((
                format!(
                    "{} · {}. {}",
                    sheet.name,
                    sheet.values.join(" · "),
                    sheet.advice
                ),
                CloseWork::PartySync,
            ));
        }
        if let Some(name) = self.encounters.run_not_saved() {
            items.push((
                format!("Run \u{201c}{name}\u{201d} could not be saved."),
                CloseWork::Run,
            ));
        }
        for (line, work) in self.sessions.close_items() {
            items.push((line, CloseWork::Session(work)));
        }
        if self.timeline.not_saved() {
            items.push(("The timeline is not saved.".to_owned(), CloseWork::Timeline));
        }
        if self.sessions.recording() {
            items.push((
                "Closing stops the recording. What is recorded so far is kept.".to_owned(),
                CloseWork::Background,
            ));
        }
        if self.sessions.processing() {
            items.push((
                "Closing stops processing. What is done is kept. Continue processing goes on from there.".to_owned(),
                CloseWork::Background,
            ));
        }
        self.check_recovery(&mut items);
        items
    }

    pub(crate) fn can_save_on_close(&self, items: &[(String, CloseWork)]) -> bool {
        !items.is_empty()
            && items.iter().all(|(_, work)| match work {
                CloseWork::Library => self.library.can_save_and_close(),
                CloseWork::Session(item) => self.sessions.can_save_on_close(*item),
                _ => false,
            })
    }

    /// Check again at the press. A failed write leaves the window open and the
    /// prompt reads the remaining work on its next draw.
    pub(crate) fn save_for_close(&mut self) -> bool {
        let items = self.unsaved_items();
        if !self.can_save_on_close(&items) {
            return false;
        }
        if items
            .iter()
            .any(|(_, work)| matches!(work, CloseWork::Library))
            && !self.library.save_for_close()
        {
            return false;
        }
        if items
            .iter()
            .any(|(_, work)| matches!(work, CloseWork::Session(_)))
            && !self.sessions.save_for_close(items.iter().any(|(_, work)| {
                matches!(work, CloseWork::Session(sessions::page::CloseWork::Form))
            }))
        {
            return false;
        }
        true
    }

    /// The two readers of World notes, with the way back to each one's edit.
    pub(crate) fn world_readers(&self) -> [(&crate::world::Reader, ReaderOwner); 2] {
        [
            (&self.world_page.reader, CloseWork::World),
            (&self.lookup.reader, CloseWork::Lookup),
        ]
    }

    /// Resolve names only for an explicit request, never to paint a closed rail link.
    pub(crate) fn world_edits(&self) -> Vec<(String, CloseWork)> {
        let mut edits = Vec::new();
        for (reader, owner) in self.world_readers() {
            // A field and the prose can remember different names after a rename.
            // A reader has only one destination for the two edits.
            let mut seen = std::collections::HashSet::new();
            for (id, name) in reader.unsaved_edits() {
                if seen.insert(id) {
                    edits.push((name, owner(id)));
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
            .any(|(reader, _)| reader.unsaved(id))
    }

    /// What is unsure, always where the DM looks (principle 6).
    pub(crate) fn statuses(&self) -> Vec<(Status<'static>, Option<RailAction>)> {
        use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};

        let c = colors();
        let mut statuses = Vec::new();
        let mut draft = |word, action| {
            statuses.push((
                Status {
                    icon: icons::DRAFT,
                    word,
                    color: c.document.unsaved,
                },
                Some(action),
            ))
        };
        if self.library.dirty() {
            draft(LIBRARY_DRAFT, Resume(CloseWork::Library));
        }
        if self.campaign_content.dirty_repairs().next().is_some() {
            draft("Repair drafts", Resume(CloseWork::CampaignRepair));
        }
        if self.world_page.dirty() {
            draft(WORLD_REPAIR_DRAFT, Resume(CloseWork::WorldRepair));
        }
        if self.world_page.has_generated() {
            draft(world::page::UNSAVED_NPC, Resume(CloseWork::WorldNpc));
        }
        if self.lookup.generated_name().is_some() {
            draft(world::page::UNSAVED_NPC, Resume(CloseWork::LookupNpc));
        }
        if self.encounters.encounter_dirty() {
            draft(self.encounters.draft_word(), Encounter);
        }
        if self.encounters.creature_dirty() {
            draft(encounters::CREATURE_DRAFT, RailAction::Creature);
        }
        for form in SettingsForm::ALL {
            if form.unsaved(self) {
                draft(form.draft_word(), Resume(CloseWork::Settings(form)));
            }
        }
        if self.sessions.folder_missing() {
            statuses.push((
                Status {
                    icon: icons::WARN,
                    word: "Session folder not found",
                    color: c.result.warning,
                },
                Some(Resume(CloseWork::SessionFiles)),
            ));
        }
        if self.timeline.unreadable().is_some() {
            statuses.push((
                Status {
                    icon: icons::ERROR,
                    word: "Timeline not readable",
                    color: c.document.invalid,
                },
                Some(Resume(CloseWork::Timeline)),
            ));
        }
        let filing = self
            .run_fact
            .as_ref()
            .is_some_and(|fact| !matches!(fact.state, timeline::RunState::Ended(_)));
        if filing && self.old_session {
            statuses.push((
                sessions::page::NotTonight::rail(),
                Some(Resume(CloseWork::SessionFiles)),
            ));
        }
        if self.party.sync_stopped {
            statuses.push((party::SyncStopped::rail(), Some(SyncStopped)));
        }
        if let Some(owner) = self.party.conflicted_sheet() {
            statuses.push((
                Status {
                    icon: icons::WARN,
                    word: if self.party.unconfirmed() {
                        splat_party::combat_sync::UNSENT_SHEET_CHANGES
                    } else {
                        "Combat sync conflict"
                    },
                    color: c.sync.conflict,
                },
                Some(SyncConflict(owner)),
            ));
        }
        statuses
    }
}
