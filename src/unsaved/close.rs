use super::*;
use crate::CloseState;
use splat_content::recovery::{Backup as DirectWrite, Discard};
use uuid::Uuid;
/// Only a decision on the current prompt can retire fallback copies. No
/// approval follows a campaign switch or a change of warnings during Apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseReview {
    opening: crate::design::memo::Revision,
    backups: Vec<Discard>,
    campaign: Option<Uuid>,
    items: Vec<(String, CloseWork)>,
    saved_party: bool,
    run_warning: Option<String>,
}

impl CloseReview {
    pub fn read(app: &Splat) -> Option<Self> {
        let CloseState::Prompt(opening) = app.close_state else {
            return None;
        };
        let (items, run_warning) = app.close_work();
        let saved_party = app.recovery.campaign_saved()
            && items.iter().any(|(_, work)| work.effect == Effect::Sheet);
        let backups = items
            .iter()
            .filter_map(|(_, work)| {
                app.recovery
                    .campaign
                    .as_ref()?
                    .drafts
                    .review(work.fallback(app)?)
            })
            .collect();
        Some(Self {
            opening,
            backups,
            campaign: app.campaigns.active_id(),
            items,
            saved_party,
            run_warning,
        })
    }

    pub fn can_keep(&self, app: &Splat) -> bool {
        !self.backups.is_empty()
            && self.backups.len()
                == self
                    .items
                    .iter()
                    .filter(|(_, work)| !(self.saved_party && work.effect == Effect::Sheet))
                    .count()
            && app.recovery.campaign_saved()
    }

    pub fn keep(&self, root: &mut SplatRoot) -> bool {
        root.checkpoint_for_close();
        let app = &root.app;
        !app.campaign_content.applying() && self.current(app) && self.can_keep(app)
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }
    fn resume(&self) -> Option<CloseWork> {
        self.items
            .iter()
            .find(|(_, work)| work.loses_on_close(self.saved_party))
            .or_else(|| self.items.first())
            .map(|(_, work)| work.clone())
    }

    pub fn current(&self, app: &Splat) -> bool {
        !self.items.is_empty() && Self::read(app).as_ref() == Some(self)
    }

    /// Only the wait itself can supply an approval. A cancelled wait and
    /// a stale button have no way to revive an earlier close decision.
    pub fn finish_wait(root: &mut SplatRoot) -> bool {
        let app = &mut root.app;
        let CloseState::AfterApply(saved) = &mut app.close_state else {
            return false;
        };
        let Some(review) = saved.take() else {
            app.close_state = CloseState::Open;
            return false;
        };
        app.close_state = CloseState::Prompt(review.opening);
        review.discard(root)
    }

    pub fn discard(&self, root: &mut SplatRoot) -> bool {
        root.checkpoint_for_close();
        let app = &mut root.app;
        if !self.current(app) {
            return false;
        }
        if app.campaign_content.applying() {
            app.close_state = CloseState::AfterApply(Some(Box::new(self.clone())));
            return false;
        }
        app.recovery.discard_failed_writes(&self.backups);
        true
    }
}

use std::rc::Rc;

/// Effects that can change the choices for a whole group of rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Effect {
    Edit,
    Job,
    Inventory,
    Action,
    Sheet,
    Sync { loses: bool },
    Copy,
    RunWarning,
    Warning,
}

#[derive(Clone)]
pub(super) struct Write {
    pub offered: Rc<dyn Fn(&Splat) -> bool>,
    pub editor: Editor,
    pub details: bool,
    pub save: fn(&mut Splat, bool, &mut Vec<String>) -> bool,
}

/// A line carries its own return action. Nothing needs to look its owner up again.
#[derive(Clone)]
pub(crate) struct CloseWork {
    place: Option<&'static str>,
    open: Rc<dyn Fn(&mut SplatRoot)>,
    protection: Protection,
    pub(super) effect: Effect,
    pub(super) write: Option<Write>,
    pub(crate) link: Link,
    remedy: Option<String>,
    /// Stable within the campaign, even for equal labels or a different row order.
    local_id: Option<String>,
}

// Equality identifies a close decision or a reader link. The two Library creation
// forms share a place and protection, but only the rail uses their distinct callbacks.
impl PartialEq for CloseWork {
    fn eq(&self, other: &Self) -> bool {
        self.local_id == other.local_id
            && self.remedy == other.remedy
            && (self.place, self.protection, self.effect, self.link)
                == (other.place, other.protection, other.effect, other.link)
    }
}
impl Eq for CloseWork {}
impl std::fmt::Debug for CloseWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (self.place, self.protection, self.effect, self.link).fmt(f)
    }
}

impl CloseWork {
    pub(crate) fn place(&self) -> Option<&'static str> {
        self.place
    }
    #[cfg(test)]
    pub(crate) fn credential(&self) -> bool {
        self.protection == Protection::Credential
    }

    pub(crate) fn local(
        place: &'static str,
        key: &'static str,
        owner: String,
        open: impl Fn(&mut SplatRoot) + 'static,
    ) -> Self {
        Self {
            local_id: Some(format!("{key}:{owner}")),
            ..Self::new(place, Protection::Draft(key), open)
        }
    }

    /// A review remains reachable from a failed write, even without an editor.
    pub(crate) fn review(mut self, reason: &'static str) -> Self {
        self.remedy = Some(reason.to_owned());
        self
    }

    pub(crate) fn local_choice(&self) -> Option<(&str, Option<&str>)> {
        Some((self.local_id.as_deref()?, self.remedy.as_deref()))
    }

    pub(super) fn new(
        place: &'static str,
        protection: Protection,
        open: impl Fn(&mut SplatRoot) + 'static,
    ) -> Self {
        Self {
            place: Some(place),
            protection,
            open: Rc::new(open),
            effect: Effect::Edit,
            write: None,
            link: Link::Plain,
            remedy: None,
            local_id: None,
        }
    }
    pub(super) fn page(page: Page, protection: Protection) -> Self {
        Self::new(page.name(), protection, move |root| root.app.page = page).link(Link::Page(page))
    }
    pub(super) fn stay(effect: Effect) -> Self {
        Self {
            place: None,
            effect,
            ..Self::new("", Protection::Decision, |_| {})
        }
    }
    pub(super) fn link(mut self, link: Link) -> Self {
        self.link = link;
        self
    }
    pub(super) fn remedy(mut self, remedy: Option<String>) -> Self {
        self.remedy = remedy;
        self
    }

    pub(super) fn effect(mut self, effect: Effect) -> Self {
        self.effect = effect;
        self
    }

    // Checking a write can parse the entire note. Only the close prompt and its Save
    // action need this answer.
    fn offered_write(&self, app: &Splat) -> Option<&Write> {
        self.write.as_ref().filter(|write| (write.offered)(app))
    }

    fn loses_on_close(&self, saved_party: bool) -> bool {
        match self.effect {
            Effect::Job | Effect::Inventory | Effect::Action | Effect::RunWarning => false,
            Effect::Sheet => !saved_party,
            Effect::Sync { loses } => loses,
            Effect::Edit | Effect::Copy | Effect::Warning => true,
        }
    }

    /// A switch will checkpoint these forms once more before releasing their editors.
    pub(super) fn parked(&self, app: &Splat) -> bool {
        app.recovery.campaign_saved()
            && app.recovery.campaign.as_ref().is_some_and(|file| {
                matches!(self.protection, Protection::Draft(key) if file.drafts.is_open(key))
            })
    }

    fn fallback(&self, app: &Splat) -> Option<DirectWrite> {
        match self.protection {
            Protection::Backup(key) => Some(key),
            Protection::Reader(..) => self.protection.direct(app).then_some(DirectWrite::World),
            Protection::Draft(_) | Protection::Decision | Protection::Credential => None,
        }
    }
}

pub(crate) fn resume(root: &mut SplatRoot, work: &CloseWork) {
    (work.open)(root);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Protection {
    Credential,
    Draft(&'static str),
    Backup(DirectWrite),
    Reader(&'static Reader, uuid::Uuid),
    Decision,
}

pub(super) fn matches_key(name: &str, key: &str) -> bool {
    key == name || (name.ends_with('/') && key.starts_with(name))
}

impl Protection {
    fn owns(&self, key: &str) -> bool {
        match self {
            Self::Draft(name) => matches_key(name, key),
            Self::Reader(reader, _) => matches_key(reader.key, key),
            Self::Backup(_) | Self::Decision | Self::Credential => false,
        }
    }

    fn direct(&self, app: &Splat) -> bool {
        match self {
            Self::Reader(reader, id) => app.world_notes.texts().unsaved_at(*id, reader.place),
            Self::Decision | Self::Draft(_) | Self::Backup(_) | Self::Credential => false,
        }
    }
}

impl Splat {
    pub(crate) fn unsaved_items(&self) -> Lines {
        self.close_work().0
    }

    /// A written file needs no rescue. Show its warning beside any other
    /// decision without changing the actions that decision offers.
    fn close_work(&self) -> (Lines, Option<String>) {
        let mut items = self.close_rows().finish();
        items.extend(self.recovery.at_risk.iter().cloned());
        self.check_recovery(&mut items);
        let warning = self.encounters.run().and_then(|run| run.folder_warning());
        if items.is_empty()
            && let Some(words) = warning
        {
            items.push((
                words,
                CloseWork::page(Page::Run, Protection::Decision).effect(Effect::RunWarning),
            ));
            return (items, None);
        }
        (items, warning)
    }

    fn check_recovery(&self, items: &mut Vec<(String, CloseWork)>) {
        for file in self.recovery.files() {
            if let Some((error, writing)) = file.failure() {
                if (file.drafts.changed() || writing)
                    && (file.drafts.open_keys().next().is_none()
                        || file
                            .drafts
                            .open_keys()
                            .any(|key| !items.iter().any(|(_, work)| work.protection.owns(key))))
                    || file.drafts.invalid()
                {
                    items.push((error.to_owned(), CloseWork::stay(Effect::Warning)));
                }
                continue;
            }
            items.retain(|(_, work)| {
                let protection = work.protection;
                protection.direct(self) || !file.drafts.open_keys().any(|key| protection.owns(key))
            });
        }
    }
}

/// A request to open a draft is always separate from the safe default.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) enum Keep {
    Stay(&'static str),
    Review(&'static str),
    Edit(&'static str),
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) enum Save {
    Copy,
    Edits,
    None,
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) struct ClosePlan {
    pub title: String,
    pub first: CloseWork,
    pub discard_label: &'static str,
    pub advice: &'static str,
    pub lines: Vec<(String, Option<CloseWork>)>,
    pub keep: Keep,
    pub failure: Option<String>,
    pub loses: bool,
    pub review: bool,
    pub connect: bool,
    pub save: Save,
}
impl CloseReview {
    pub(crate) fn plan(&self, app: &Splat) -> Option<ClosePlan> {
        let items = &self.items;
        let first = self.resume()?;
        let saved_party = self.saved_party;
        let only_party = saved_party && items.iter().all(|(_, work)| work.effect == Effect::Sheet);
        let only_sync = items.len() == 1 && matches!(first.effect, Effect::Sync { .. });

        let only_run_unsaved = items.len() == 1 && first.effect == Effect::Copy;
        let sync_loss = items
            .iter()
            .any(|(_, work)| matches!(work.effect, Effect::Sync { loses: true }));
        let background = items.iter().all(|(_, work)| work.effect == Effect::Job);
        let stops = items.iter().any(|(_, work)| work.effect == Effect::Job);
        let loses = items
            .iter()
            .any(|(_, work)| work.loses_on_close(saved_party));
        let can_save = items
            .iter()
            .all(|(_, work)| work.offered_write(app).is_some());
        let conflict = app.encounters.run().and_then(|run| run.strip().conflict);
        let signed_out = app.settings.signed_out();
        let (title, keep, discard_label, advice) = if background {
            (
                if app.sessions.recording() {
                    "Recording has not finished"
                } else {
                    "Processing has not finished"
                },
                if app.sessions.recording() {
                    Keep::Stay("Keep recording")
                } else {
                    Keep::Stay("Keep processing")
                },
                "Stop and close",
                "",
            )
        } else if only_party {
            (
                splat_party::combat_sync::UNSENT_SHEET_CHANGES,
                Keep::Review("Review sheet changes"),
                "Close now",
                "Closing keeps these changes on this computer. Splat will ask before sending them when you return.",
            )
        } else if items.len() == 1 && first.effect == Effect::RunWarning {
            (
                "Before you close",
                Keep::Review("Keep running"),
                "Close now",
                "",
            )
        } else if only_run_unsaved {
            (
                "This run could not be saved",
                Keep::Review("Keep running"),
                "Close and lose changes",
                "Closing loses changes since the last save.",
            )
        } else if only_sync {
            (
                if conflict.is_some() {
                    "Sync conflict"
                } else if signed_out {
                    "Changes not sent to D&D Beyond"
                } else {
                    "Sync has not finished"
                },
                Keep::Review("Keep running"),
                if sync_loss {
                    "Close and lose changes"
                } else {
                    "Close now"
                },
                if sync_loss && conflict.is_some() {
                    "Review the conflict. Wait for D&D Beyond to confirm your changes before closing."
                } else if sync_loss && signed_out {
                    "Connect and finish sync before closing to keep these changes."
                } else if sync_loss {
                    "Keep running and finish sync before closing to keep these changes."
                } else if conflict.is_some()
                    && let Some(advice) = app
                        .encounters
                        .run()
                        .and_then(|run| run.conflict_advice(false))
                {
                    advice
                } else if signed_out {
                    "Connect to send these changes. Closing keeps the saved run."
                } else {
                    "Keep running to finish sync. Closing keeps the saved run."
                },
            )
        } else {
            (
                if loses {
                    "Unsaved changes"
                } else {
                    "Before you close"
                },
                if loses && let Some(place) = first.place() {
                    Keep::Edit(place)
                } else {
                    Keep::Stay("Stay open")
                },
                if loses {
                    "Close and lose changes"
                } else if stops {
                    "Stop and close"
                } else {
                    "Close now"
                },
                if saved_party {
                    "Splat keeps unsent sheet changes on this computer and asks before sending them when you return."
                } else if sync_loss {
                    "Finish sync before closing to keep your changes to the sheet."
                } else {
                    ""
                },
            )
        };
        let title = if background {
            app.sessions
                .recording_label()
                .map(|label| format!("“{label}” is recording"))
                .or_else(|| {
                    app.sessions
                        .processing_label()
                        .map(|label| format!("“{label}” is processing"))
                })
                .unwrap_or_else(|| title.to_owned())
        } else if only_sync && let Some(name) = &conflict {
            format!("{name} has a sync conflict")
        } else {
            title.to_owned()
        };
        let (review, connect) = (
            (only_sync || sync_loss) && conflict.is_some(),
            (only_party || only_sync || sync_loss) && signed_out,
        );
        let show = !only_sync
            || conflict.is_none()
            || sync_loss
            || app
                .encounters
                .run()
                .is_some_and(|run| run.syncs().values().any(|sync| sync.awaiting_action()));

        let failure = if only_run_unsaved {
            app.encounters
                .run()
                .and_then(|run| run.copy_failure.as_deref())
                .map(str::to_owned)
        } else {
            None
        };
        let mut lines = Vec::new();
        let mut groups = BTreeMap::new();
        let mut ordered = Vec::new();
        for (line, work) in items
            .iter()
            .filter(|(_, work)| show && work.effect != Effect::Warning)
        {
            let link = (items.len() > 1 && work.effect == Effect::Edit && work.place.is_some())
                .then(|| work.clone());
            let index = work.remedy.as_ref().map_or(ordered.len(), |reason| {
                *groups.entry(reason).or_insert(ordered.len())
            });
            if index == ordered.len() {
                ordered.push((work.remedy.as_deref(), Vec::new()));
            }
            ordered[index].1.push((line.clone(), link));
        }
        for (remedy, mut group) in ordered {
            if let Some(reason) = remedy {
                if let [(line, _)] = group.as_mut_slice() {
                    line.push(' ');
                    line.push_str(reason);
                } else {
                    lines.push((reason.to_owned(), None));
                }
            }
            lines.extend(group);
        }
        if let Some(warning) = &self.run_warning {
            lines.push((warning.clone(), None));
        }
        Some(ClosePlan {
            title,
            first,
            discard_label,
            advice,
            lines,
            keep,
            failure,
            loses,
            review,
            connect,
            save: if only_run_unsaved {
                Save::Copy
            } else if can_save {
                Save::Edits
            } else {
                Save::None
            },
        })
    }
}
impl Splat {
    /// Rebuild the rows at the press. Check every row before writing the
    /// first file. Each editor writes once, in display order.
    pub(crate) fn save_for_close(&mut self, receipts: &mut Vec<String>) -> bool {
        let mut writes: Vec<Write> = Vec::new();
        for (_, work) in self.unsaved_items() {
            let Some(write) = work.offered_write(self) else {
                return false;
            };
            if let Some(batch) = writes.iter_mut().find(|batch| batch.editor == write.editor) {
                batch.details |= write.details;
            } else {
                writes.push(write.clone());
            }
        }
        !writes.is_empty()
            && writes
                .into_iter()
                .all(|write| (write.save)(self, write.details, receipts))
    }
}

pub(crate) fn resume_campaign_repair(root: &mut SplatRoot, path: &str) {
    if root
        .app
        .campaign_content
        .dirty_repairs()
        .any(|held| held == path)
    {
        root.app.page = Page::Campaign;
        root.app.set_campaign_tab(crate::CampaignTab::Packages);
        root.pages.campaigns.repairs_open.insert(path.to_owned());
        root.pages.campaigns.focus_repair = Some(path.to_owned());
    }
}

pub(crate) fn resume_repair(root: &mut SplatRoot, path: &str) {
    let app = &mut root.app;
    if let Some(campaign) = app.campaigns.active_campaign()
        && app.world_page.dirty_repairs().any(|held| held == path)
    {
        app.page = Page::World;
        app.world_page.press_repair(&campaign, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_state::Store;

    #[test]
    fn character_recovery_only_clears_its_own_close_warning() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("ui.json"));
        let campaign = Campaign::local(Uuid::from_u128(1), "First", dir.path().join("first"));
        let mut app = Splat::default();
        app.recovery.open(&store, Some(&campaign));
        let file = app.recovery.campaign.as_mut().unwrap();
        use splat_content::recovery::{Editor, Kind};
        let editor = Editor::default();
        file.drafts
            .claim::<String>(&editor, Kind::PARTY_CHARACTER)
            .0
            .update(&mut file.drafts, "Ael");
        file.save(None);
        assert!(app.recovery.campaign_saved());
        assert_eq!(app.recovery.status().unwrap().word, "Draft saved locally");
        let file = app.recovery.campaign.as_mut().unwrap();
        // Both editors are still open at the next checkpoint.
        file.drafts
            .open(&editor, Kind::PARTY_CHARACTER)
            .unwrap()
            .unchanged(&mut file.drafts);
        file.drafts
            .claim::<String>(&editor, Kind::WORLD_NPC)
            .0
            .update(&mut file.drafts, "Mae");
        file.save(None);
        assert_eq!(app.recovery.status().unwrap().word, "Drafts saved locally");
        let mut items = [
            character(),
            inventory(),
            sheet_action(),
            review_sheet(),
            CloseWork::stay(Effect::Job),
        ]
        .map(|work| (String::new(), work))
        .to_vec();
        app.check_recovery(&mut items);
        assert_eq!(
            items
                .iter()
                .map(|(_, work)| work.effect)
                .collect::<Vec<_>>(),
            [
                Effect::Inventory,
                Effect::Action,
                Effect::Sheet,
                Effect::Job
            ]
        );
        assert!(!items.iter().any(|(_, work)| work.loses_on_close(true)));
        assert!(items.iter().any(|(_, work)| work.loses_on_close(false)));
        assert!(character().loses_on_close(true));
        app.close_state = CloseState::Prompt(crate::design::memo::Revised::new(()).revision());
        let mut shown = CloseReview::read(&app).unwrap();
        shown.saved_party = true;
        shown.items = items;
        shown.items.push((String::new(), timeline_file()));
        assert!(
            shown.resume() == Some(timeline_file()),
            "Keep editing leads to the draft at risk before a saved sheet"
        );
        assert!(
            !shown.current(&app),
            "a change in the warnings ends the decision"
        );

        // A run warning adds a line to each decision. Compare the whole plan,
        // including the first editor, its actions and any recovery advice.
        let mut cases = vec![
            world_repair(),
            world_npc(),
            lookup_npc(),
            character(),
            inventory(),
            sheet_action(),
            review_sheet(),
            timeline_file(),
            encounter(),
            session(Session::NewTemplate),
            CloseWork::stay(Effect::Job),
            CloseWork::stay(Effect::Warning),
            CloseWork::page(Page::Run, Decision).effect(Effect::Sync { loses: true }),
            CloseWork::page(Page::Run, Decision).effect(Effect::Sync { loses: false }),
            CloseWork::page(Page::Run, Decision).effect(Effect::Copy),
        ];
        cases.extend(world_readers().map(|reader| reader.destination(Uuid::nil())));
        let mut editable = library();
        editable.write.as_mut().unwrap().offered = Rc::new(|_| true);
        cases.push(editable);
        for work in cases {
            shown.items = vec![("Other work.".into(), work)];
            shown.run_warning = None;
            let mut expected = shown.plan(&app).unwrap();
            expected.lines.push(("Folder unconfirmed.".into(), None));
            shown.run_warning = Some("Folder unconfirmed.".into());
            assert_eq!(
                shown.plan(&app).unwrap(),
                expected,
                "a fight warning keeps the other choices"
            );
        }
    }
}
