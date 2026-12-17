//! Campaign → Packages' reads and acts, free of any toolkit, for the GPUI tab
//! (`src/gui/pages/campaigns/packages.rs`).
use super::{
    CampaignContent, Cause, ContentFault, ContentPress, LastCheck, MISSING_CAMPAIGN, PageResult,
    Payload, end_results, manifest_mark, manifest_on_disk, missing_package, needed_by,
    package_count, removal_of,
};
use crate::campaigns::Campaigns;
use crate::content_workspace::{EntryRef, PackageSelection, Selection};
use crate::design::memo::Revised;
use crate::design::outcome::plain::PlainLine;
use crate::design::save_row::{DraftOrigin, DraftState, Primary};
use crate::design::text_draft::{DraftId, DraftKey};
use crate::persistence::Campaign;
use crate::state_context::StateContext;
use splat::character::campaign_package::Move;
use std::sync::Arc;
use uuid::Uuid;

/// What the page can show now.
pub enum Ready {
    /// No campaign is open.
    NoCampaign,
    /// The previous campaign has changes: Discard and switch, or go back to it.
    PreviousUnsaved,
    /// The page for this campaign.
    Page(Campaign),
}

/// The save row above the package list.
pub struct SaveBar {
    /// The choices differ from Campaign.md.
    pub(super) changed: bool,
    origin: DraftOrigin,
    /// The repair that blocks Save, in words.
    pub(super) repair: Option<String>,
    /// A repair's draft blocks Reload from disk.
    pub reload_blocked: bool,
    primary: Primary,
}

impl SaveBar {
    /// The same decision for the row, Ctrl+S and the write.
    pub fn state(&self) -> DraftState<'_> {
        let mut state =
            DraftState::new(self.origin, self.changed.into(), self.primary).locks_campaign();
        if self.origin == DraftOrigin::New {
            state = state.repairs("Save creates Campaign.md.");
        }
        if let Some(reason) = &self.repair {
            state = state.waits(reason);
        }
        state
    }
}

/// An invalid note in repair (`repair_section`): its message, and its editor while open.
pub struct RepairRow {
    pub key: DraftKey,
    pub path: String,
    /// The message's words (`ContentFault::Unreadable`): the file and, while closed, what is
    /// wrong.
    pub words: String,
    /// The open editor's save row. A closed editor cannot take Ctrl+S.
    pub state: Option<DraftState<'static>>,
    /// What is wrong, for the message (none while the editor is open).
    pub problem: Option<String>,
    /// The draft and the line Save's check marks.
    pub draft: String,
    pub error_line: Option<usize>,
}

/// One package row.
pub struct PackageRow {
    pub id: Uuid,
    pub name: String,
    pub checked: bool,
    pub indeterminate: bool,
    pub selected: bool,
    /// `All chosen · 42 entries`, after a fault mark.
    pub detail: String,
    /// The fault mark's icon and words, when its manifest has a fault.
    pub mark: Option<(crate::design::Tone, &'static str)>,
    /// `Ember Cultist uses its entries.` (`users_words`)
    pub note: Option<String>,
    pub note_short: Option<String>,
}

/// One entry row of the package on the right.
pub struct EntryRow {
    pub id: Uuid,
    pub name: String,
    pub subtitle: String,
    pub path: String,
    /// `needed by Ember Cultist`, when another choice needs it.
    pub needed: Option<String>,
    pub checked: bool,
    /// Needed by another choice: it stays chosen.
    pub locked: Option<String>,
}

/// The package on the right.
pub struct PackageView {
    pub id: Uuid,
    pub name: String,
    pub count: usize,
    pub all: bool,
    pub required: usize,
    pub chosen: bool,
}

/// One row of `Included automatically`.
pub struct NeededRow {
    pub id: Uuid,
    pub name: String,
    pub detail: String,
}

/// `Campaign package: changes to review` (`reconcile_section`): what the last check found. Nothing
/// moves until the DM applies it.
pub enum Review {
    /// An Apply runs: its writes are under way.
    Applying,
    /// The changes, and `Apply N changes` with its refusal.
    List {
        rows: Arc<ReviewRows>,
        /// `Apply 1 change`, `Apply 2 changes`.
        apply: String,
        /// Why Apply cannot run now.
        refusal: Option<&'static str>,
    },
}

/// The review's rows, worded once for the proposals and ticks they were made from, and how many
/// are ticked.
pub struct ReviewRows {
    pub rows: Vec<ReviewRow>,
    /// Available changes come first. Show the rest under their own heading.
    pub available: usize,
    pub chosen_rows: usize,
    /// The keys of the ticked changes that can apply: what Apply sends, and what its label
    /// counts (two rows can share a key). Each check or tick makes a new revision,
    /// even when two checks return the same keys.
    chosen: Revised<std::collections::BTreeSet<String>>,
}

/// One change to review, in words: what it is, and what Apply does with it. A move that an
/// earlier Apply did not finish, and a removal that stopped half way, each say so.
fn review_words(proposal: &splat::character::campaign_package::Proposal) -> String {
    if proposal.is_holding() {
        return format!(
            "{}: finish its removal; a removal stopped half way",
            proposal.name
        );
    }
    let change = match &proposal.change {
        Move::ToPackage(package) => format!("move to {package}"),
        Move::ToCampaign => {
            "move back to the campaign package; its package is no longer chosen".to_owned()
        }
        Move::Forget => "remove; no current entry uses it".to_owned(),
        Move::Unknown => "cannot be checked".to_owned(),
        Move::Finish { waiting } if waiting.is_empty() => "finish its move".to_owned(),
        Move::Finish { waiting } => format!(
            "finish its move; {} must be saved again",
            crate::design::and_list(waiting)
        ),
    };
    // The DM's word for the kind (the one table, `dm_words`), in the sentence's case:
    // `Hearth Rules (rule group)`, never the file's `rule_group`.
    let kind = splat::content::dm_words::kind_word(&proposal.kind).to_lowercase();
    format!("{} ({kind}): {change}", proposal.name)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How often the review's rows were worded (tests).
    pub static REVIEW_WORDINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One change the check found.
pub struct ReviewRow {
    key: String,
    /// `Witch Bolt (spell): move to Player's Handbook`.
    pub words: String,
    pub name: String,
    /// Why this change is unavailable.
    pub blocked: Option<String>,
    pub review_file: Option<(Uuid, String)>,
    /// Ticked: Apply carries it out.
    pub chosen: bool,
}

/// What Apply says about itself (`reconcile_section`'s hint).
pub const APPLY_HINT: &str = "Sheets follow the change. Package notes get the D&D Beyond ID and keep their words. Old notes go to archives.";

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How often `entry_ids` filtered and sorted a package's entries (tests).
    pub static ENTRY_SORTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Entry names read on this thread: by a package search with words, counted as the index
    /// gives them (only those its words can match), and by the making of a package's index.
    pub static NAMES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Catalogue entries read on this thread for the page's counts and its affected encounters
    /// (`Counted::new`, at a change of the closure): a quiet frame reads none.
    pub static CATALOGUE_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The issues above the package list.
pub struct Issues {
    pub heading: String,
    /// The Campaign.md flags, each with whether it offers `Choose in Rules and runs`.
    pub flags: Vec<(String, bool)>,
    /// The issue list shows (no repair or missing package hides it).
    pub shown: bool,
    /// Other errors, in their words.
    pub errors: Vec<String>,
    /// Missing dependencies, with one repair per owner of the missing link.
    pub missing: Vec<(String, Vec<(String, crate::requests::LibraryRepair)>)>,
    /// Campaign entries that need something gone, each a way to open it.
    pub affected: Vec<(Uuid, String)>,
}

impl CampaignContent {
    /// The page's work before it draws (`show`'s first steps): a new campaign's load, a load
    /// that came in, and recovery of local drafts.
    pub fn prepare(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        drafts: Option<&mut splat_content::recovery::Drafts>,
    ) -> Ready {
        let Some(active) = campaigns.active_campaign() else {
            return Ready::NoCampaign;
        };
        if self
            .active
            .as_ref()
            .is_none_or(|c| c.id != active.id || c.path != active.path)
        {
            if self.dirty() {
                return Ready::PreviousUnsaved;
            }
            self.reload(ctx, campaigns, active.clone());
        } else if self.refresh_pending {
            if self.dirty() {
                self.reload_with_drafts(ctx, campaigns, active.clone());
            } else {
                self.reload(ctx, campaigns, active.clone());
            }
        }
        if self.loading() {
            self.take_load(campaigns, &active);
            // Present the recovered values before the DM can edit the loaded ones.
            if !self.loading()
                && let Some(drafts) = drafts
            {
                self.recover(drafts);
            }
        }
        self.uses.follow(ctx, &active);
        Ready::Page(active)
    }

    /// `Discard and switch campaign`.
    pub fn discard_and_switch(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        if let Some(active) = campaigns.active_campaign() {
            self.reload(ctx, campaigns, active);
        }
    }

    /// The page is loading.
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    /// The page's errors as its content: each error's words, and for a missing Campaign.md the
    /// words and the action that writes it.
    pub fn content_errors(
        &self,
        campaigns: &Campaigns,
        active: &Campaign,
        missing_folder: bool,
    ) -> (Option<(String, Option<&'static str>)>, Option<String>) {
        let error = self.error.as_ref().and_then(|error| {
            // The folder message already gives this exact read failure and both repairs.
            if missing_folder
                && *error
                    == splat_content::file_fault::on_read(&active.path)(
                        std::io::ErrorKind::NotFound.into(),
                    )
            {
                return None;
            }
            if error.contains(MISSING_CAMPAIGN) {
                let (preview, action) = campaigns.campaign_write_preview(active);
                Some((preview, Some(action)))
            } else {
                Some((error.clone(), None))
            }
        });
        let check = match &self.reconcile.latest {
            LastCheck::Failed(words) => Some(words.clone()),
            _ => None,
        };
        (error, check)
    }

    /// The campaign folder is missing: `Create campaign folder`.
    pub fn create_folder(&mut self, ctx: &StateContext, campaigns: &Campaigns, active: &Campaign) {
        match std::fs::create_dir_all(&active.path) {
            Ok(()) => self.reload(ctx, campaigns, active.clone()),
            Err(e) => {
                self.fail_or_content(splat_content::file_fault::on_make_folder(&active.path)(e))
            }
        }
    }

    /// The page's footer, as plain lines.
    pub fn footer_lines(
        &self,
        campaigns: &Campaigns,
        active: &Campaign,
    ) -> Vec<PlainLine<ContentPress>> {
        let frame = crate::design::outcome::PaneFrame::new();
        self.page_footer_with(&frame, campaigns, active)
            .into_plain()
    }

    /// A press in the page's footer.
    pub fn footer_press(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        active: &Campaign,
        press: crate::design::outcome::Press<ContentPress>,
    ) {
        let write = press.id == ContentPress::WriteCampaign;
        self.press_result(ctx, campaigns, Some(press));
        if write {
            self.write_campaign_now(campaigns, active);
        }
    }

    /// The save row above the package list.
    pub fn save_bar(&mut self) -> Option<SaveBar> {
        let snapshot = self.snapshot.as_mut()?;
        snapshot.refresh();
        let document = &snapshot.document;
        let changed = document.changed(&self.saved_selections);
        if changed {
            // While the choices differ from Campaign.md, Discard's result has ended.
            end_results(&mut self.results, document.campaign.id, |payload| {
                matches!(payload, Payload::Discarded { .. })
            });
        } else {
            snapshot.conflicting_choices = None;
        }
        // The lock as the load read the campaign's files; the write asks again (`save`).
        let repair = if self.pending.is_some() {
            Some("Wait for the campaign to load.".to_owned())
        } else if snapshot.conflicting_choices.is_some() {
            Some(super::recovery::CHANGED.to_owned())
        } else {
            snapshot
                .catalogue
                .unknown_note
                .as_deref()
                .map(crate::content_workspace::save_lock_words)
        };
        Some(SaveBar {
            changed,
            origin: if document.baseline.is_none() {
                DraftOrigin::New
            } else {
                DraftOrigin::Saved
            },
            repair,
            reload_blocked: self.repairs.iter().any(super::Repair::dirty),
            primary: Primary::Draft,
        })
    }

    /// `Discard` beside the changed choices: Campaign.md's choices come back, with an Undo.
    pub fn discard_choices(&mut self) {
        let Some(snapshot) = self.snapshot.as_mut() else {
            return;
        };
        let document = &mut snapshot.document;
        end_results(&mut self.results, document.campaign.id, |payload| {
            matches!(payload, Payload::Package { .. })
        });
        let payload = Payload::Discarded {
            file: document.campaign.path.join(&document.path),
            selections: std::mem::replace(&mut document.selections, self.saved_selections.clone()),
            baseline: document.baseline.clone(),
            conflicting_choices: snapshot.conflicting_choices.take(),
        };
        super::new_result_of(self, payload);
    }

    /// `Reload from disk`.
    pub fn reload_now(&mut self, ctx: &StateContext, campaigns: &Campaigns, active: &Campaign) {
        self.reload(ctx, campaigns, active.clone());
    }

    /// The issues above the package list.
    pub fn issues(&mut self, active: &Campaign) -> Option<Issues> {
        let snapshot = self.snapshot.as_mut()?;
        snapshot.issue_lines(active.id);
        // A repair replaces the catalogue message for its own file only.
        let errors: Vec<String> = snapshot
            .issues
            .iter()
            .flatten()
            .filter(|error| {
                !self.repairs.iter().any(|repair| {
                    error
                        .strip_prefix(&repair.path)
                        .is_some_and(|rest| rest.starts_with(": "))
                })
            })
            .cloned()
            .collect();
        let catalogue = &snapshot.catalogue;
        let document = &snapshot.document;
        let closure = &snapshot.closure;
        let affected: Vec<_> = snapshot.counted.affected.clone();
        let flags: Vec<(String, bool)> = catalogue
            .entries
            .get(&active.id)
            .map(|entry| entry.entry.flags.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|flag| {
                (
                    format!(
                        "Campaign.md, {}",
                        flag.message.replacen("Line ", "line ", 1)
                    ),
                    flag.kind == splat::content::layout::FlagKind::RuleChoice,
                )
            })
            .collect();
        // Count before separating missing dependencies from the other errors. A missing
        // entry can be the only issue, and it still needs a way to open its repair.
        if errors.is_empty() && flags.is_empty() {
            return None;
        }
        let shown = !missing_package(catalogue, document)
            && removal_of(&self.results, active.id).is_none_or(|removed| removed.users.none());
        let mut heading = crate::content_actions::content_issue_count(errors.len() + flags.len());
        if !affected.is_empty() {
            heading.push_str(" · ");
            heading.push_str(&crate::design::count(
                affected.len(),
                "affected encounter",
                "affected encounters",
            ));
        }
        let missing = closure
            .missing_dependencies
            .iter()
            .map(|issue| {
                let mut owners = issue
                    .owners
                    .iter()
                    .filter_map(|id| {
                        let path = catalogue.file_path_of(*id)?;
                        let owner = &catalogue.entries[id].entry;
                        let line = issue.target.as_ref().and_then(|target| {
                            splat::content::list_formats::row_linking(owner, target)
                        });
                        let label = match line {
                            Some(line) => crate::design::outcome::with_line_number(
                                format_args!("Repair {} in Library", owner.name),
                                line,
                            ),
                            None => {
                                format!("Repair {} in Library · {}", owner.name, issue.reference)
                            }
                        };
                        Some((
                            label,
                            crate::requests::LibraryRepair {
                                path: path.to_path_buf(),
                                link: issue
                                    .target
                                    .clone()
                                    .map(|target| (target, issue.message.clone())),
                            },
                        ))
                    })
                    .collect::<Vec<_>>();
                owners.sort_by(|a, b| a.0.cmp(&b.0));
                (issue.message.clone(), owners)
            })
            .collect();
        let errors = errors
            .into_iter()
            .filter(|error| {
                !closure
                    .missing_dependencies
                    .iter()
                    .any(|issue| issue.message.as_str() == error.as_str())
            })
            .collect();
        Some(Issues {
            heading,
            flags,
            shown,
            errors,
            missing,
            affected,
        })
    }

    /// The package rows, left.
    pub fn package_rows(&self, campaigns: &Campaigns) -> Vec<PackageRow> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let catalogue = &snapshot.catalogue;
        let document = &snapshot.document;
        catalogue
            .modules
            .iter()
            .filter(|module| !module.private)
            .map(|module| {
                let existing = document
                    .selections
                    .iter()
                    .position(|s| catalogue.resolve_ref(&s.package).ok() == Some(module.id));
                let counts = snapshot.counted.packages.get(&module.id);
                let total = counts.map_or(0, |counts| counts.total);
                let ticked = counts.map_or(0, |counts| counts.ticked);
                let required = counts.map_or(0, |counts| counts.required);
                let all =
                    existing.is_some_and(|i| document.selections[i].selection == Selection::All);
                let indeterminate = !all && ticked > 0;
                let checked = all;
                let mark = catalogue.manifest_problems.get(&module.id).map(|problem| {
                    let folder = campaigns
                        .modules()
                        .iter()
                        .find(|known| known.id == module.id);
                    manifest_mark(folder.zip(catalogue.entries.get(&module.id)).is_some_and(
                        |(folder, entry)| manifest_on_disk(folder, &entry.entry.path, problem),
                    ))
                });
                let mut note_short = None;
                let note = (existing.is_none() && required > 0)
                    .then(|| {
                        counts?;
                        let selection = PackageSelection::all(Some(module.name.clone()), module.id);
                        let users = self.uses.of(&selection, catalogue);
                        if let [(_, first), (_, second), rest @ ..] = users.notes.as_slice()
                            && !rest.is_empty()
                        {
                            note_short = Some(format!(
                                "{first}, {second} and {} more use its entries.",
                                rest.len()
                            ));
                        }
                        super::users_words(&users, false).map(|words| words.as_str().to_owned())
                    })
                    .flatten();
                PackageRow {
                    id: module.id,
                    name: snapshot.label(module.id),
                    checked,
                    indeterminate,
                    selected: !self.dependencies && self.module == Some(module.id),
                    detail: package_count(ticked, required, total, all),
                    mark,
                    note,
                    note_short,
                }
            })
            .collect()
    }

    /// A mixed box chooses the whole package. Undo restores the exact pending choice,
    /// including references the current catalogue cannot resolve.
    pub fn toggle_package(&mut self, campaign: Uuid, module: Uuid, enabled: bool) {
        let Some(snapshot) = self.snapshot.as_mut() else {
            return;
        };
        let catalogue = &snapshot.catalogue;
        let document = &snapshot.document;
        if campaign != document.campaign.id {
            return;
        }
        let Some(name) = catalogue
            .modules
            .iter()
            .find(|m| m.id == module)
            .map(|m| m.name.clone())
        else {
            return;
        };
        let existing = document
            .selections
            .iter()
            .position(|s| catalogue.resolve_ref(&s.package).ok() == Some(module));
        if existing.map_or(!enabled, |i| {
            enabled && document.selections[i].selection == Selection::All
        }) {
            return;
        }
        let label = snapshot.label(module);
        let document = &mut snapshot.document;
        let before = existing.map(|i| (i, document.selections.remove(i)));
        if enabled {
            let at = existing.unwrap_or(document.selections.len());
            let selection = before.as_ref().map_or_else(
                || PackageSelection::all(Some(name.clone()), module),
                |(_, previous)| PackageSelection {
                    selection: Selection::All,
                    ..previous.clone()
                },
            );
            document.selections.insert(at, selection);
        }
        super::new_result_of(
            self,
            Payload::Package {
                module,
                name: label,
                before,
                action: if enabled {
                    super::PackageAction::Whole
                } else {
                    super::PackageAction::Clear
                },
            },
        );
    }

    /// A press on a package row: its entries show on the right.
    pub fn select_package(&mut self, module: Uuid) {
        self.module = Some(module);
        self.dependencies = false;
    }

    /// `Included automatically`.
    pub fn select_needed(&mut self) {
        self.dependencies = true;
    }

    /// The right column shows `Included automatically`.
    pub fn needed_shown(&self) -> bool {
        self.dependencies
    }

    /// How many entries the campaign's choices need.
    pub fn needed_count(&self) -> usize {
        self.snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.closure.required.len())
    }

    /// The search of the right column.
    pub fn search_words(&self) -> &str {
        &self.search
    }

    pub fn set_search(&mut self, words: &str) {
        self.search = words.to_owned();
    }

    /// `Included automatically` that hold the search's words, in name order: worked out once
    /// for the closure and the words (`Needed::holding`), so the list draws only the rows in
    /// view (`needed_row`).
    pub fn needed_found(&mut self) -> Arc<Vec<Uuid>> {
        let words = self.search.to_lowercase();
        match self.snapshot.as_mut() {
            Some(snapshot) => snapshot.needed.holding(words),
            None => Arc::default(),
        }
    }

    /// Row `row` of `found` (`needed_found`).
    pub fn needed_row(&self, found: &[Uuid], row: usize) -> Option<NeededRow> {
        let snapshot = self.snapshot.as_ref()?;
        let id = *found.get(row)?;
        let catalogue = &snapshot.catalogue;
        let reasons = snapshot.closure.required.get(&id)?;
        let entry = catalogue.entries.get(&id)?;
        let owner = snapshot.entry_owner(entry);
        Some(NeededRow {
            id,
            name: entry.entry.name.clone(),
            detail: format!(
                "{} · {owner} · {}",
                crate::design::reader::human_label(&entry.entry.kind),
                needed_by(reasons.iter().cloned())
            ),
        })
    }

    /// The users of one automatically included entry. Names alone can refer to several files.
    pub fn needed_users(&self, id: Uuid) -> Vec<(Uuid, String)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let users = snapshot.closure.users.get(&id).into_iter().flatten();
        Self::user_labels(snapshot, users)
    }

    pub(super) fn user_labels<'a>(
        snapshot: &super::Snapshot,
        users: impl Iterator<Item = &'a Uuid>,
    ) -> Vec<(Uuid, String)> {
        let mut users = users
            .filter_map(|user| {
                let entry = &snapshot.catalogue.entries.get(user)?.entry;
                Some((*user, format!("{} · {}", entry.name, entry.path)))
            })
            .collect::<Vec<_>>();
        users.sort_by(|a, b| a.1.cmp(&b.1));
        // The row menu uses each command's words as its key. Only equal names
        // and paths need the same source label as the row above the menu.
        let mut shown = std::collections::HashSet::new();
        for group in users.chunk_by_mut(|a, b| a.1 == b.1) {
            let shared = group.len() > 1;
            for (user, name) in group {
                if shared {
                    let owner = snapshot.entry_owner(&snapshot.catalogue.entries[user]);
                    *name = format!("{owner} · {name}");
                }
                // A package can itself be named Campaign.
                if shown.contains(name.as_str()) {
                    *name = format!("{name} · {user}");
                }
                shown.insert(name.as_str());
            }
        }
        users
    }

    /// The package on the right (the chosen one, else the first).
    pub fn package_view(&mut self) -> Option<PackageView> {
        let snapshot = self.snapshot.as_ref()?;
        let catalogue = &snapshot.catalogue;
        let document = &snapshot.document;
        let module = catalogue
            .modules
            .iter()
            .find(|m| !m.private && Some(m.id) == self.module)
            .or_else(|| catalogue.modules.iter().find(|m| !m.private))?;
        let selection_index = document
            .selections
            .iter()
            .position(|s| catalogue.resolve_ref(&s.package).ok() == Some(module.id));
        let counts = snapshot.counted.packages.get(&module.id)?;
        let all =
            selection_index.is_some_and(|i| document.selections[i].selection == Selection::All);
        let view = PackageView {
            id: module.id,
            name: snapshot.label(module.id),
            count: counts.total,
            all,
            required: counts.required,
            chosen: selection_index.is_some(),
        };
        self.module = Some(module.id);
        Some(view)
    }

    /// The entries of the package on the right that match the search, sorted by name: worked
    /// out once per package, search words and read, so the list builds only the rows it shows
    /// (`entry_row`).
    pub fn entry_ids(&mut self) -> std::sync::Arc<Vec<Uuid>> {
        let Some(module) = self.module else {
            return std::sync::Arc::default();
        };
        let Some(snapshot) = self.snapshot.as_mut() else {
            return std::sync::Arc::default();
        };
        let key = (module, self.search.to_lowercase());
        if let Some((kept, ids)) = &snapshot.entry_ids
            && *kept == key
        {
            return ids.clone();
        }
        #[cfg(any(test, feature = "test-support"))]
        ENTRY_SORTS.with(|sorts| sorts.set(sorts.get() + 1));
        let catalogue = &snapshot.catalogue;
        let ids = match catalogue.modules.iter().find(|m| m.id == module) {
            Some(package) => {
                // The entries whose names the words can be in, in the package's order (the
                // snapshot's index of this package); with no words, all of them: the list.
                let candidates: Vec<usize> = match snapshot.entry_words.get(&module) {
                    Some(names) if !key.1.is_empty() => names.holding_phrase(&key.1),
                    _ => (0..package.entries.len()).collect(),
                };
                #[cfg(any(test, feature = "test-support"))]
                if !key.1.is_empty() {
                    NAMES_READ.with(|read| read.set(read.get() + candidates.len()));
                }
                let mut ids: Vec<Uuid> = candidates
                    .into_iter()
                    .map(|at| package.entries[at])
                    .filter(|id| catalogue.selectable(*id))
                    .filter(|id| {
                        catalogue.entries[id]
                            .entry
                            .name
                            .to_lowercase()
                            .contains(&key.1)
                    })
                    .collect();
                ids.sort_by_cached_key(|id| catalogue.entries[id].entry.name.to_lowercase());
                ids
            }
            None => Vec::new(),
        };
        let ids = std::sync::Arc::new(ids);
        snapshot.entry_ids = Some((key, ids.clone()));
        ids
    }

    /// One entry row of the package on the right, as the choices stand now.
    pub fn entry_row(&self, id: Uuid) -> Option<EntryRow> {
        let snapshot = self.snapshot.as_ref()?;
        let entry = &snapshot.catalogue.entries.get(&id)?.entry;
        let closure = &snapshot.closure;
        let required = closure.required.get(&id);
        Some(EntryRow {
            id,
            name: entry.name.clone(),
            subtitle: snapshot.subtitles.get(&id).cloned().unwrap_or_default(),
            path: entry.path.clone(),
            needed: required.map(|reasons| needed_by(reasons.iter().cloned())),
            checked: closure.direct.contains(&id) || required.is_some(),
            locked: required.map(|reasons| {
                format!(
                    "{} is needed by {}, so it stays selected.",
                    entry.name,
                    reasons.iter().cloned().collect::<Vec<_>>().join(", ")
                )
            }),
        })
    }

    /// An entry's box in the package on the right.
    pub fn toggle_entry(&mut self, module: Uuid, id: Uuid, checked: bool) {
        let Some(snapshot) = self.snapshot.as_mut() else {
            return;
        };
        snapshot.refresh();
        let catalogue = &snapshot.catalogue;
        let document = &mut snapshot.document;
        let Some(package) = catalogue.modules.iter().find(|m| m.id == module) else {
            return;
        };
        let Some(entry) = catalogue
            .entries
            .get(&id)
            .filter(|entry| entry.owner == module && !entry.private && catalogue.selectable(id))
        else {
            return;
        };
        if snapshot.closure.required.contains_key(&id)
            || snapshot.closure.direct.contains(&id) == checked
        {
            return;
        }
        let selection_index = document
            .selections
            .iter()
            .position(|s| catalogue.resolve_ref(&s.package).ok() == Some(module));
        end_results(
            &mut self.results,
            document.campaign.id,
            |payload| matches!(payload, Payload::Package { module: own, .. } if *own == module),
        );
        let mut before = None;
        match selection_index {
            Some(at) => {
                match &mut document.selections[at].selection {
                    Selection::All => {
                        before = Some((at, document.selections[at].clone()));
                        document.selections[at].selection = Selection::Selected {
                            entries: package
                                .entries
                                .iter()
                                .copied()
                                .filter(|other| *other != id && catalogue.selectable(*other))
                                .map(EntryRef::id)
                                .collect(),
                        };
                    }
                    Selection::Selected { entries } if checked => entries.push(EntryRef::id(id)),
                    Selection::Selected { entries } => {
                        entries.retain(|r| catalogue.resolve_ref(r).ok() != Some(id))
                    }
                }
                if matches!(&document.selections[at].selection, Selection::Selected { entries } if entries.is_empty())
                {
                    document.selections.remove(at);
                }
            }
            None if checked => document.selections.push(PackageSelection {
                name: Some(package.name.clone()),
                package: EntryRef::id(module),
                selection: Selection::Selected {
                    entries: vec![EntryRef::id(id)],
                },
            }),
            None => return,
        }
        if before.is_some() {
            let name = snapshot.label(module);
            super::new_result_of(
                self,
                Payload::Package {
                    module,
                    name,
                    before,
                    action: super::PackageAction::Manual,
                },
            );
            return;
        }
        // A leaf without users can change only its own direct choice and the two counts.
        if !snapshot.closure.users.contains_key(&id)
            && matches!(splat::content::required_references(&entry.entry),
                splat::content::Requirements::Known(refs) if refs.is_empty())
            && let Some(counts) = snapshot.counted.packages.get_mut(&module)
        {
            #[cfg(any(test, feature = "test-support"))]
            CATALOGUE_READ.with(|count| count.set(count.get() + 1));
            if checked {
                snapshot.closure.direct.insert(id);
                counts.ticked += 1;
                snapshot.counted.chosen += 1;
            } else {
                snapshot.closure.direct.remove(&id);
                counts.ticked -= 1;
                snapshot.counted.chosen -= 1;
            }
            document.recount = false;
        }
    }

    /// Open an entry in Lookup (a needed entry, an entry's name).
    pub fn open_in_lookup(&mut self, id: Uuid) {
        self.open_lookup = Some(id);
    }

    /// The invalid notes in repair, in order, each with its message (`repair_section`);
    /// `open` says whose editor is open. While the editor is open, the message keeps the same
    /// words and the cause moves to the save row (round 25 FD1).
    pub fn repair_rows(&self, open: &dyn Fn(&str) -> bool) -> Vec<RepairRow> {
        self.repairs
            .iter()
            .map(|repair| {
                let open = open(&repair.path);
                let problem = match (&repair.refusal, &repair.failure) {
                    _ if open => None,
                    (Some(refusal), _) => Some(refusal.clone()),
                    (None, Some(_)) => None,
                    (None, None) => Some("The repair has not been saved".into()),
                };
                let fault = ContentFault::Unreadable {
                    path: &repair.path,
                    problem: problem.as_deref(),
                };
                let words = match repair.diagnosis().filter(|_| open) {
                    Some(found) => {
                        crate::design::outcome::fault_words(&ContentFault::RepairRefused {
                            path: &repair.path,
                            found: &found,
                        })
                        .to_string()
                    }
                    None => crate::design::outcome::fault_words(&fault).to_string(),
                };
                RepairRow {
                    key: repair.draft.key(),
                    path: repair.path.clone(),
                    words,
                    state: open.then(|| Self::repair_state(repair)),
                    problem,
                    draft: repair.draft.as_str().to_owned(),
                    error_line: repair.error_line,
                }
            })
            .collect()
    }

    fn repair_state(repair: &super::Repair) -> DraftState<'static> {
        let mut state = DraftState::new(DraftOrigin::Saved, repair.dirty().into(), Primary::Draft)
            .locks_campaign();
        if let Some(found) = repair.diagnosis() {
            state = state.check(found.into_owned());
        }
        if repair.failure.is_some() {
            state = state.not_saved();
        }
        state
    }

    fn current_repair(repairs: &mut [super::Repair], key: DraftKey) -> Option<&mut super::Repair> {
        repairs
            .iter_mut()
            .find(|row| row.draft.key() == key && row.dirty())
    }

    /// Typing follows one editor through successive revisions. A reload gives a new
    /// draft its own identity, even if the same path needs repair again.
    pub fn edit_repair(&mut self, id: DraftId, words: &str) {
        let Some(active) = &self.active else {
            return;
        };
        let Some(repair) = self
            .repairs
            .iter_mut()
            .find(|row| row.draft.key().draft() == id)
        else {
            return;
        };
        if repair.draft.as_str() == words {
            return;
        }
        let _ = repair.draft.replace(words);
        repair.draft_changed(active, &mut self.repair_checks);
        if repair.dirty() {
            end_results(
                &mut self.results,
                active.id,
                |payload| matches!(payload, Payload::RepairDiscard { path, .. } if *path == repair.path),
            );
        }
    }

    /// Save and Discard act only on the exact words their row showed.
    pub fn discard_repair(&mut self, key: DraftKey) {
        let Some(active) = &self.active else {
            return;
        };
        let Some(repair) = Self::current_repair(&mut self.repairs, key) else {
            return;
        };
        let path = repair.path.clone();
        let baseline = repair.baseline.as_str().to_owned();
        let text = repair.draft.replace(&baseline);
        repair.draft_changed(active, &mut self.repair_checks);
        end_results(
            &mut self.results,
            active.id,
            |payload| matches!(payload, Payload::RepairDiscard { path: p, .. } if *p == path),
        );
        let stamp = self.repair_stamp;
        self.repair_stamp += 1;
        super::new_result_of(
            self,
            Payload::RepairDiscard {
                stamp,
                path,
                baseline,
                text,
            },
        );
    }

    /// Save rechecks the draft and refreshes the dependencies, keeping the other drafts.
    pub fn save_repair(&mut self, ctx: &StateContext, campaigns: &Campaigns, key: DraftKey) {
        let Some(active) = &self.active else {
            return;
        };
        if campaigns
            .original_campaign(active.id, &active.path)
            .is_err()
        {
            return;
        }
        let Some(repair) = Self::current_repair(&mut self.repairs, key) else {
            return;
        };
        let path = repair.path.clone();
        if repair.save(active) {
            // A repair saved: the last act succeeded, so an older failure is no longer its
            // answer (it stays in its own repair's message).
            self.answer = None;
            self.repairs.retain(|row| row.path != path);
            self.reload_with_drafts(ctx, campaigns, active.clone());
        } else if let Some(failure) = repair.failure.clone() {
            self.fail(Cause::NotSaved { path }, failure);
        }
    }

    /// Keep the original draft baselines until take_load can compare them
    /// with the new catalogue and report any conflicting package choices.
    fn reload_with_drafts(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        campaign: Campaign,
    ) {
        self.refresh_pending = false;
        self.reconcile.checked_at = None;
        let modules = campaigns.modules().to_vec();
        self.pending = Some(ctx.background(move || super::load_snapshot(&campaign, &modules)));
    }

    /// The changes to review, while there are any or an Apply runs.
    pub fn review(&mut self) -> Option<Review> {
        if self.applying() {
            return Some(Review::Applying);
        }
        let reconcile = &mut self.reconcile;
        let LastCheck::Changes(changes) = &mut reconcile.latest else {
            return None;
        };
        let rows = changes
            .rows
            .get_or_insert_with(|| {
                #[cfg(any(test, feature = "test-support"))]
                REVIEW_WORDINGS.with(|count| count.set(count.get() + 1));
                let mut rows = changes
                    .proposals
                    .iter()
                    .map(|proposal| ReviewRow {
                        key: proposal.key.clone(),
                        words: review_words(proposal),
                        name: proposal.name.clone(),
                        blocked: proposal.blocked.clone(),
                        review_file: proposal.review_file.clone(),
                        chosen: proposal.blocked.is_none()
                            && !reconcile.declined.contains(&proposal.key),
                    })
                    .collect::<Vec<_>>();
                rows.sort_by_key(|row| row.blocked.is_some());
                let chosen = rows
                    .iter()
                    .filter(|row| row.chosen)
                    .map(|row| row.key.clone())
                    .collect();
                Arc::new(ReviewRows {
                    available: changes.available,
                    chosen_rows: rows.iter().filter(|row| row.chosen).count(),
                    rows,
                    chosen: Revised::new(chosen),
                })
            })
            .clone();
        let count = rows.chosen.len();
        let refusal = if self.reconcile.pending.is_some() {
            Some("Checking the campaign package…")
        } else if rows.available == 0 {
            Some("Resolve the issues above before applying these changes.")
        } else if self.selections_changed() {
            Some("Save or discard your selection changes first.")
        } else if count == 0 {
            Some("Tick a change to apply it.")
        } else {
            None
        };
        Some(Review::List {
            rows,
            // With nothing ticked, the button has no count.
            apply: if count == 0 {
                "Apply changes".to_owned()
            } else {
                format!("Apply {}", crate::design::count(count, "change", "changes"))
            },
            refusal,
        })
    }

    /// A click belongs to one check and one set of ticks, even when the next
    /// check happens to reuse a proposal key or row number.
    fn current_review(&mut self, shown: &ReviewRows) -> Option<&mut super::Changes> {
        if self.applying() {
            return None;
        }
        let LastCheck::Changes(changes) = &mut self.reconcile.latest else {
            return None;
        };
        let current = changes.rows.as_ref()?.chosen.revision();
        (current == shown.chosen.revision()).then_some(changes)
    }

    pub fn toggle_change(&mut self, shown: &ReviewRows, at: usize) {
        let Some(row) = shown.rows.get(at).filter(|row| row.blocked.is_none()) else {
            return;
        };
        self.select_rows(shown, std::slice::from_ref(row), !row.chosen);
    }

    /// Change only the eligible rows in this review. Keep decisions about held rows.
    pub fn select_changes(&mut self, shown: &ReviewRows, selected: bool) {
        self.select_rows(shown, &shown.rows[..shown.available], selected);
    }

    fn select_rows(&mut self, shown: &ReviewRows, rows: &[ReviewRow], selected: bool) {
        let Some(changes) = self.current_review(shown) else {
            return;
        };
        changes.rows = None;
        for row in rows {
            if selected {
                self.reconcile.declined.remove(&row.key);
            } else {
                self.reconcile.declined.insert(row.key.clone());
            }
        }
    }

    /// Apply the changes the DM reviewed, only while that same list can still apply.
    pub fn apply_changes(&mut self, ctx: &StateContext, campaigns: &Campaigns, shown: &ReviewRows) {
        let Some(active) = campaigns.active_campaign() else {
            return;
        };
        if self.reconcile.campaign != Some(active.id)
            || !matches!(self.review(), Some(Review::List { refusal: None, .. }))
        {
            return;
        }
        let Some(changes) = self.current_review(shown) else {
            return;
        };
        let reviewed = changes
            .proposals
            .iter()
            .filter(|proposal| proposal.blocked.is_none() && shown.chosen.contains(&proposal.key))
            .cloned()
            .collect();
        self.end_plain(PageResult::Applied);
        // A new act: an older failure no longer answers the last act.
        self.answer = None;
        self.start_check(ctx, campaigns, active, Some(super::Act::Apply(reviewed)));
    }

    /// The words of the newest failed answer, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn failure_words(&self) -> Option<&str> {
        self.answer.as_ref().map(|answer| answer.words.as_str())
    }

    /// Runs the campaign package check now, as `tick` does when one is due (tests do not tick it).
    #[cfg(any(test, feature = "test-support"))]
    pub fn check_now(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        if let Some(active) = campaigns.active_campaign()
            && self.reconcile.pending.is_none()
        {
            self.start_check(ctx, campaigns, active, None);
        }
    }
}
