use super::{
    CampaignContent, FileAction, FileState, LastCheck, MISSING_CAMPAIGN, manifest_mark,
    manifest_on_disk, needed_by, package_count,
};
use crate::campaigns::Campaigns;
use crate::content_workspace::{EntryRef, PackageSelection, Selection};
use crate::design::Save;
use crate::design::memo::Revised;
use crate::design::text_draft::{DraftId, DraftKey};
use crate::persistence::Campaign;
use crate::state_context::StateContext;
use splat::character::campaign_package::Move;
use std::sync::Arc;
use uuid::Uuid;

pub enum Ready {
    NoCampaign,
    PreviousUnsaved,
    Page(Campaign),
}

pub struct RepairRow {
    pub key: DraftKey,
    pub path: String,
    pub words: String,
    pub tone: crate::design::Tone,
    pub state: Option<Save<'static>>,
    pub draft: String,
    pub error_line: Option<usize>,
}

pub struct PackageRow {
    pub id: Uuid,
    pub name: String,
    pub checked: bool,
    pub indeterminate: bool,
    pub selected: bool,
    pub detail: String,
    pub mark: Option<(crate::design::Tone, &'static str)>,
    pub note: Option<String>,
    pub note_short: Option<String>,
}

pub struct EntryRow {
    pub id: Uuid,
    pub name: String,
    pub subtitle: String,
    pub path: String,
    pub needed: Option<String>,
    pub checked: bool,
    pub locked: Option<String>,
}

pub struct PackageView {
    pub id: Uuid,
    pub name: String,
    pub count: usize,
    pub all: bool,
    pub required: usize,
    pub chosen: bool,
}

pub struct NeededRow {
    pub id: Uuid,
    pub name: String,
    pub detail: String,
}

pub enum Review {
    Applying,
    List {
        rows: Arc<ReviewRows>,
        apply: String,
        refusal: Option<&'static str>,
    },
}

pub struct ReviewRows {
    pub rows: Vec<ReviewRow>,
    pub available: usize,
    pub chosen_rows: usize,
    chosen: Revised<std::collections::BTreeSet<String>>,
}

fn review_words(proposal: &splat::character::campaign_package::Proposal) -> String {
    let change = match &proposal.change {
        Move::ToPackage(package) => format!("move to {package}"),
        Move::ToCampaign => {
            "move back to the campaign package; its package is no longer chosen".to_owned()
        }
        Move::Forget => "remove; no current entry uses it".to_owned(),
        Move::Unknown => "cannot be checked".to_owned(),
        Move::UpdateSheet => "update links to the chosen definitions".to_owned(),
    };
    let kind = splat::content::dm_words::kind_word(&proposal.kind).to_lowercase();
    format!("{} ({kind}): {change}", proposal.name)
}

pub struct ReviewRow {
    key: String,
    pub words: String,
    pub name: String,
    pub blocked: Option<String>,
    pub review_file: Option<(Uuid, String)>,
    pub chosen: bool,
}
pub const APPLY_HINT: &str = "Moves update sheets and add D&D Beyond IDs to package notes. Archive unused notes in a separate review.";

pub struct Issues {
    pub heading: String,
    pub flags: Vec<(String, bool)>,
    pub errors: Vec<String>,
    pub missing: Vec<(String, Vec<(String, crate::requests::LibraryRepair)>)>,
    pub affected: Vec<(Uuid, String)>,
}

impl CampaignContent {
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
            self.take_load(campaigns);
            if !self.loading()
                && let Some(drafts) = drafts
            {
                self.recover(drafts);
            }
        }
        self.uses.follow(ctx, &active);
        Ready::Page(active)
    }

    pub fn discard_and_switch(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        if let Some(active) = campaigns.active_campaign() {
            self.reload(ctx, campaigns, active);
        }
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    pub fn content_errors(
        &self,
        campaigns: &Campaigns,
        active: &Campaign,
        missing_folder: bool,
    ) -> (Option<(String, Option<&'static str>)>, Option<String>) {
        let error = self.error.as_ref().and_then(|error| {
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

    pub fn create_folder(&mut self, ctx: &StateContext, campaigns: &Campaigns, active: &Campaign) {
        match std::fs::create_dir_all(&active.path) {
            Ok(()) => self.reload(ctx, campaigns, active.clone()),
            Err(e) => {
                self.answer = Some(splat_content::file_fault::on_make_folder(&active.path)(e))
            }
        }
    }

    pub fn save_bar(&mut self) -> Option<Save<'static>> {
        let snapshot = self.snapshot.as_mut()?;
        snapshot.refresh();
        let document = &snapshot.document;
        let changed = document.changed();
        if changed {
            self.acts.changed("discard");
        } else {
            snapshot.conflicting_choices = None;
        }
        let repair = if self.pending.is_some() {
            Some("Wait for the campaign to load.".to_owned())
        } else if snapshot.conflicting_choices.is_some() {
            Some(super::recovery::CHANGED.to_owned())
        } else {
            snapshot.catalogue.unknown_note.as_deref().map(|path| {
                if self.repairs.iter().any(|r| r.path == path && r.ready()) {
                    format!("Save the repair to {path} first.")
                } else {
                    crate::content_workspace::save_lock_words(path)
                }
            })
        };
        Some(Save {
            changed,
            waits: repair.map(Into::into),
            ..Save::default()
        })
    }

    pub fn discard_choices(&mut self) {
        self.clear_choices();
        let Some(s) = &mut self.snapshot else {
            return;
        };
        let d = &mut s.document;
        let file = d.campaign.path.join(&d.path);
        let choices = d.ordered();
        let baseline = d.baseline.clone();
        let conflict = s.conflicting_choices.take();
        d.replace(&s.catalogue, self.saved_selections.as_ref().clone());
        self.acts.done(
            "discard",
            "Discarded the Package selections draft.",
            "Undo discard of Package selections",
            move |page| {
                FileState::read(&file, baseline.as_deref().map(str::as_bytes))
                    .verify(FileAction::Write)?;
                let s = page.current()?;
                s.document.replace(&s.catalogue, choices.clone());
                s.conflicting_choices.clone_from(&conflict);
                Ok(())
            },
        );
    }

    pub fn reload_now(&mut self, ctx: &StateContext, campaigns: &Campaigns, active: &Campaign) {
        self.reload(ctx, campaigns, active.clone());
    }

    pub fn issues(&mut self, active: &Campaign) -> Option<Issues> {
        let snapshot = self.snapshot.as_mut()?;
        snapshot.issue_lines(active.id);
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
        if errors.is_empty() && flags.is_empty() {
            return None;
        }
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
                let mut labels = std::collections::HashMap::new();
                let mut groups = std::collections::HashMap::<_, Vec<_>>::new();
                for id in &issue.owners {
                    groups
                        .entry(&catalogue.entries[id].entry.name)
                        .or_default()
                        .push(id);
                }
                for group in groups.into_values().filter(|group| group.len() > 1) {
                    labels.extend(Self::user_labels(catalogue, group.into_iter()));
                }
                let mut owners = issue
                    .owners
                    .iter()
                    .filter_map(|id| {
                        let path = catalogue.file_path_of(*id)?;
                        let owner = &catalogue.entries[id].entry;
                        let line = issue.target.as_ref().and_then(|target| {
                            splat::content::list_formats::row_linking(owner, target)
                        });
                        let name = labels.get(id).unwrap_or(&owner.name);
                        let label = match line {
                            Some(line) => crate::design::outcome::with_line_number(
                                format_args!("Repair {name} in Library"),
                                line,
                            ),
                            None => {
                                format!("Repair {name} in Library · {}", issue.reference)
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
            errors,
            missing,
            affected,
        })
    }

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
                let existing = document.choices.chosen(module.id);
                let counts = snapshot.counted.packages.get(&module.id);
                let total = counts.map_or(0, |counts| counts.total);
                let ticked = counts.map_or(0, |counts| counts.ticked);
                let required = counts.map_or(0, |counts| counts.required);
                let all = existing.is_some_and(|s| s.selection == Selection::All);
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
                let note = (!document.choices.enabled(module.id) && required > 0)
                    .then(|| {
                        let selection = PackageSelection::all(Some(module.name.clone()), module.id);
                        self.uses.of(&selection, catalogue).words.clone()
                    })
                    .flatten();
                let note_short = None;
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
        let mut choices = document.ordered();
        let existing = choices
            .iter()
            .position(|s| catalogue.resolve_ref(&s.package).ok() == Some(module));
        if existing.map_or(!enabled, |i| {
            enabled && choices[i].selection == Selection::All
        }) {
            return;
        }
        let label = snapshot.label(module);
        let document = &mut snapshot.document;
        let before = existing.map(|i| (i, choices.remove(i)));
        if enabled {
            let at = existing.unwrap_or(choices.len());
            let selection = before.as_ref().map_or_else(
                || PackageSelection::all(Some(name.clone()), module),
                |(_, previous)| PackageSelection {
                    selection: Selection::All,
                    ..previous.clone()
                },
            );
            choices.insert(at, selection);
        }
        document.replace(catalogue, choices);
        let (words, verb) = if enabled {
            (format!("Using “{label}”."), "use")
        } else {
            (format!("Cleared “{label}”."), "clear")
        };
        self.choice(module, before, words, format!("Undo {verb} {label}"));
    }

    fn choice(
        &mut self,
        module: Uuid,
        before: Option<(usize, PackageSelection)>,
        words: String,
        label: String,
    ) {
        self.acts.done(module, words, label, move |page| {
            let s = page.current()?;
            let mut choices = s.document.ordered();
            choices.retain(|item| s.catalogue.resolve_ref(&item.package).ok() != Some(module));
            if let Some((at, old)) = &before {
                choices.insert((*at).min(choices.len()), old.clone());
            }
            s.document.replace(&s.catalogue, choices);
            Ok(())
        });
    }

    pub fn select_package(&mut self, module: Uuid) {
        self.module = Some(module);
        self.dependencies = false;
    }

    pub fn select_needed(&mut self) {
        self.dependencies = true;
    }

    pub fn needed_shown(&self) -> bool {
        self.dependencies
    }

    pub fn needed_count(&self) -> usize {
        self.snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.closure.required.len())
    }

    pub fn search_words(&self) -> &str {
        &self.search
    }

    pub fn set_search(&mut self, words: &str) {
        self.search = words.to_owned();
    }

    pub fn needed_found(&mut self) -> Arc<Vec<Uuid>> {
        let words = self.search.to_lowercase();
        match self.snapshot.as_mut() {
            Some(snapshot) => {
                snapshot
                    .needed
                    .holding(words, &snapshot.catalogue, &snapshot.closure)
            }
            None => Arc::default(),
        }
    }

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
                needed_by(reasons)
            ),
        })
    }

    pub fn needed_users(&self, id: Uuid) -> Vec<(Uuid, String)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let users = snapshot.closure.users.get(&id).into_iter().flatten();
        Self::user_labels(&snapshot.catalogue, users)
    }

    pub(super) fn user_labels<'a>(
        catalogue: &crate::content_workspace::Catalogue,
        users: impl Iterator<Item = &'a Uuid>,
    ) -> Vec<(Uuid, String)> {
        let mut users = users
            .filter_map(|user| {
                let entry = &catalogue.entries.get(user)?.entry;
                Some((*user, format!("{} · {}", entry.name, entry.path)))
            })
            .collect::<Vec<_>>();
        users.sort_by(|a, b| a.1.cmp(&b.1));
        let mut shown = std::collections::HashSet::new();
        for group in users.chunk_by_mut(|a, b| a.1 == b.1) {
            let shared = group.len() > 1;
            for (user, name) in group {
                if shared {
                    let entry = &catalogue.entries[user];
                    let owner = if entry.private {
                        "Campaign".into()
                    } else {
                        catalogue.package_label(entry.owner)
                    };
                    *name = format!("{owner} · {name}");
                }
                if shown.contains(name.as_str()) {
                    *name = format!("{name} · {user}");
                }
                shown.insert(name.as_str());
            }
        }
        users
    }

    pub fn package_view(&mut self) -> Option<PackageView> {
        let snapshot = self.snapshot.as_ref()?;
        let catalogue = &snapshot.catalogue;
        let document = &snapshot.document;
        let module = catalogue
            .modules
            .iter()
            .find(|m| !m.private && Some(m.id) == self.module)
            .or_else(|| catalogue.modules.iter().find(|m| !m.private))?;
        let selection = document.choices.chosen(module.id);
        let counts = snapshot.counted.packages.get(&module.id)?;
        let all = selection.is_some_and(|s| s.selection == Selection::All);
        let view = PackageView {
            id: module.id,
            name: snapshot.label(module.id),
            count: counts.total,
            all,
            required: counts.required,
            chosen: document.choices.enabled(module.id),
        };
        self.module = Some(module.id);
        Some(view)
    }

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
        let catalogue = &snapshot.catalogue;
        let ids = match catalogue.modules.iter().find(|m| m.id == module) {
            Some(package) => {
                let candidates: Vec<usize> = match snapshot.entry_words.get(&module) {
                    Some(names) if !key.1.is_empty() => names.holding_phrase(&key.1),
                    _ => (0..package.entries.len()).collect(),
                };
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
            needed: required.map(needed_by),
            checked: closure.direct.contains(&id) || required.is_some(),
            locked: required.map(|reasons| {
                format!(
                    "{} is needed by {}, so it stays selected.",
                    entry.name,
                    super::reason_names(reasons)
                )
            }),
        })
    }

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
        let Some(_) = catalogue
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
        self.acts.changed(module);
        if document
            .choices
            .chosen(module)
            .is_some_and(|s| s.selection == Selection::All)
        {
            let mut choices = document.ordered();
            let Some((at, choice)) = choices
                .iter_mut()
                .enumerate()
                .find(|(_, s)| s.package.id == Some(module))
            else {
                return;
            };
            let before = Some((at, choice.clone()));
            let entries: Vec<_> = package
                .entries
                .iter()
                .copied()
                .filter(|other| *other != id && catalogue.selectable(*other))
                .map(EntryRef::id)
                .collect();
            if entries.is_empty() {
                choices.remove(at);
            } else {
                choice.selection = Selection::Selected { entries };
            }
            document.replace(catalogue, choices);
            let name = snapshot.label(module);
            self.choice(
                module,
                before,
                format!("{name} now uses individual choices. Future additions are not included."),
                format!("Undo change to {name}"),
            );
            return;
        }
        document.tick(module, &package.name, id, checked);
        snapshot.tick(id, checked);
    }

    pub fn open_in_lookup(&mut self, id: Uuid) {
        self.open_lookup = Some(id);
    }

    pub fn repair_rows(&self, open: &dyn Fn(&str) -> bool) -> Vec<RepairRow> {
        self.repairs
            .iter()
            .map(|r| {
                let path = &r.path;
                let words = if let Some(problem) = r.failure.as_ref().or(r.refusal.as_ref()) {
                    format!("{path} cannot be read. {problem}")
                } else {
                    format!("The repair to {path} is ready to save.")
                };
                RepairRow {
                    key: r.draft.key(),
                    path: path.clone(),
                    words,
                    tone: if r.ready() && r.failure.is_none() {
                        crate::design::Tone::Info
                    } else {
                        crate::design::Tone::Error
                    },
                    state: open(path).then(|| Save {
                        changed: r.dirty(),
                        wrong: r.refusal.clone().map(Into::into),
                        failed: r.failure.is_some(),
                        ..Save::default()
                    }),
                    draft: r.draft.as_str().to_owned(),
                    error_line: r.error_line,
                }
            })
            .collect()
    }

    fn current_repair(repairs: &mut [super::Repair], key: DraftKey) -> Option<&mut super::Repair> {
        repairs
            .iter_mut()
            .find(|row| row.draft.key() == key && row.dirty())
    }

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
        repair.check(active);
        repair.failure = None;
        self.acts.changed(&repair.path);
    }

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
        repair.check(active);
        repair.failure = None;
        let name = path.rsplit('/').next().unwrap_or(&path);
        self.acts.done(
            path.clone(),
            format!("Discarded the {name} draft."),
            format!("Undo discard of {name}"),
            move |page| {
                let active = page.active.as_ref().ok_or("Select a campaign first.")?;
                FileState::read(&active.path.join(&path), Some(baseline.as_bytes()))
                    .verify(FileAction::Edit(&path))?;
                let r = page
                    .repairs
                    .iter_mut()
                    .find(|r| r.path == path)
                    .ok_or_else(|| format!("Reload {path} before undoing."))?;
                r.draft.replace(text.clone());
                r.check(active);
                Ok(())
            },
        );
    }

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
            self.answer = None;
            self.repairs.retain(|row| row.path != path);
            self.reload_with_drafts(ctx, campaigns, active.clone());
        }
    }

    fn reload_with_drafts(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        campaign: Campaign,
    ) {
        self.refresh_pending = false;
        self.reconcile.checked_at = None;
        self.start_read(ctx, campaigns, campaign);
    }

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
                let mut names = std::collections::HashMap::new();
                for proposal in &changes.proposals {
                    *names.entry(&proposal.name).or_insert(0) += 1;
                }
                let mut rows = changes
                    .proposals
                    .iter()
                    .map(|proposal| ReviewRow {
                        key: proposal.key.clone(),
                        words: {
                            let mut words = review_words(proposal);
                            if names[&proposal.name] > 1
                                && let Some(path) = proposal.removal_path().or_else(|| {
                                    proposal.review_file.as_ref().map(|(_, path)| path.as_str())
                                })
                            {
                                words.push_str(" · ");
                                words.push_str(path);
                            }
                            words
                        },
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
            apply: if count == 0 {
                "Apply changes".to_owned()
            } else {
                format!("Apply {}", crate::design::count(count, "change", "changes"))
            },
            refusal,
        })
    }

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
        self.acts.changed("apply");
        self.answer = None;
        self.start_check(ctx, campaigns, active, Some(super::Act::Apply(reviewed)));
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn failure_words(&self) -> Option<&str> {
        self.answer.as_deref()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn check_now(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        if let Some(active) = campaigns.active_campaign()
            && self.reconcile.pending.is_none()
        {
            self.start_check(ctx, campaigns, active, None);
        }
    }
}
