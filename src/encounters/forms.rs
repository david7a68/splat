//! The creature pane beside the roster, and a missing row’s replacement.

#![warn(deprecated)]
use super::*;
use crate::state_context::StateContext;
use model::ResultRow;

pub struct CreatureView {
    pub path: String,
    pub name: String,
    pub hp: String,
    pub armor_class: String,
    pub initiative: String,
    pub cr: String,
    pub body: String,
    pub dirty: bool,
    pub new: bool,
    pub copy_of: Option<(String, CopyTarget<usize>)>,
    pub name_warning: Option<String>,
    pub state: crate::design::save_row::SaveWord,
    pub save_blocked: Option<String>,
    pub save_primary: bool,
    pub discard: bool,
    pub error: Option<String>,
    pub focus_hp: bool,
    pub focus_name: bool,
    pub focus_cr: bool,
    pub disk: Option<disk::DiskView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatureField {
    Name,
    Hp,
    ArmorClass,
    Initiative,
    Cr,
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatureAct {
    Save,
    UseNewRow,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NarrowPane {
    Roster,
    Add,
}

pub struct UnusedCreature {
    pub name: String,
    pub package: Uuid,
    pub entry: Uuid,
    pub words: String,
}

impl Draft {
    pub(super) fn replace_missing(
        &mut self,
        selected: usize,
        creature: Uuid,
        all: bool,
        snapshot: &Snapshot,
    ) {
        let creature = snapshot.stat_id(creature);
        let old = roster_name(
            &self.setup.roster[selected],
            None,
            &snapshot.known_creature_names,
        );
        let (before, after) =
            replace_roster(&mut self.setup.roster, selected, creature, all, snapshot);
        let rows = before.len();
        let new = snapshot
            .catalogue
            .entries
            .get(&creature)
            .map_or_else(|| "the new creature".to_owned(), |e| e.entry.name.clone());
        self.new_results.push(DraftUndo::Replacement {
            before,
            after,
            words: replacement_words(&old, rows, &new),
            replaced: old,
        });
    }
}

impl Encounters {
    pub fn creature_view(&mut self) -> Option<CreatureView> {
        let editor = self.creature.as_mut()?;
        let focus = editor.focus.take();
        let copy_of = editor.copy.as_ref().map(|copy| {
            let target = self
                .draft
                .as_ref()
                .map_or(CopyTarget::Choose, |draft| copy.destination(draft));
            (copy.from.clone(), target)
        });
        let new = editor.origin == design::save_row::DraftOrigin::New && copy_of.is_none();
        let name_warning = self.snapshot.as_ref().and_then(|snapshot| {
            let own = (editor.origin == design::save_row::DraftOrigin::Saved)
                .then(|| editor.saved.name.trim().to_lowercase());
            splat_content_ui::copy_dialog::name_taken_warning(
                &editor.fields.name,
                editor.copy.as_ref().is_some_and(|copy| {
                    copy.from.trim().to_lowercase() == editor.fields.name.trim().to_lowercase()
                }),
                |lower| own.as_deref() != Some(lower) && snapshot.entry_names.contains(lower),
            )
        });
        let disk = editor.recovery.view(
            &editor.text().unwrap_or_default(),
            ("creature", &editor.fields.name),
        );
        let dirty = editor.dirty();
        let mut state = design::DraftState::new(
            editor.origin,
            if dirty {
                design::save_row::Changed::Yes
            } else {
                design::save_row::Changed::No
            },
            design::save_row::Primary::Draft,
        )
        .discard_named("Discard creature changes");
        if editor.error.is_some() {
            state = state.not_saved();
        }
        if matches!(&copy_of, Some((_, CopyTarget::Choose))) {
            state = state.waits("Choose where to put the copy first.");
        }
        Some(CreatureView {
            state: state.word(),
            save_blocked: state.save_blocked().map(str::to_owned),
            save_primary: matches!(state.save_weight(), design::save_row::SaveWeight::Primary),
            discard: state.discard_shown(),
            path: editor.path.clone(),
            name: editor.fields.name.clone(),
            hp: editor.fields.hp.clone(),
            armor_class: editor.fields.armor_class.clone(),
            initiative: editor.fields.initiative.clone(),
            cr: editor.fields.cr.clone(),
            body: editor.fields.body.to_string(),
            dirty,
            new,
            copy_of,
            name_warning,
            error: editor.error.clone(),
            focus_hp: focus == Some(CreatureField::Hp),
            focus_name: focus == Some(CreatureField::Name),
            focus_cr: focus == Some(CreatureField::Cr),
            disk,
        })
    }

    pub fn creature_open(&self) -> bool {
        self.creature.is_some()
    }

    pub fn edit_creature(&mut self, field: CreatureField, words: &str) {
        let Some(editor) = self.creature.as_mut() else {
            return;
        };
        match field {
            CreatureField::Name => editor.fields.name = words.to_owned(),
            CreatureField::Hp => editor.fields.hp = words.to_owned(),
            CreatureField::ArmorClass => editor.fields.armor_class = words.to_owned(),
            CreatureField::Initiative => editor.fields.initiative = words.to_owned(),
            CreatureField::Cr => editor.fields.cr = words.to_owned(),
            CreatureField::Body => {
                if editor.fields.body.as_str() != words {
                    let _ = editor.fields.body.replace(words);
                }
            }
        }
    }

    pub fn creature_act(&mut self, act: CreatureAct, active: &Campaign, modules: &[Module]) {
        match act {
            CreatureAct::Save => self.save_creature(active, modules),
            CreatureAct::UseNewRow => {
                if let Some(copy) = self
                    .creature
                    .as_mut()
                    .and_then(|editor| editor.copy.as_mut())
                    && let Some(draft) = self.draft.as_ref()
                    && copy.destination(draft) == CopyTarget::Choose
                {
                    copy.encounter = draft.id;
                    copy.target = CopyTarget::NewRow;
                }
            }
            CreatureAct::Close => {
                self.after_panes(Some(CreatureStep::Close));
            }
        }
    }

    pub fn creature_disk_choice(&mut self, choice: crate::design::DraftChoice) {
        let Some(editor) = self.creature.as_mut() else {
            return;
        };
        if choice == crate::design::DraftChoice::Keep {
            if let Some(change) = editor.recovery.accept() {
                editor.path = change.path;
                editor.baseline = change.text.unwrap_or_default();
                editor.error = None;
            }
        } else {
            self.after_panes(Some(CreatureStep::Close));
        }
    }

    pub fn narrow_pane(&self) -> NarrowPane {
        match self.editor_pane {
            EditorPane::Roster => NarrowPane::Roster,
            EditorPane::Add => NarrowPane::Add,
        }
    }

    pub fn show_narrow_pane(&mut self, pane: NarrowPane) {
        self.editor_pane = match pane {
            NarrowPane::Roster => EditorPane::Roster,
            NarrowPane::Add => EditorPane::Add,
        };
    }

    pub fn replacement_rows(
        &mut self,
        query: &str,
        start: usize,
        size: usize,
    ) -> (Vec<ResultRow>, usize, usize) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return (Vec::new(), 0, 0);
        };
        let words = query.trim().to_lowercase();
        let all = match &self.replacements {
            Some((revision, old, all)) if *revision == snapshot.revision && *old == words => all,
            _ => {
                let ranked = replacement_indices(&snapshot.creatures, &words);
                &self
                    .replacements
                    .insert((snapshot.revision, words, ranked))
                    .2
            }
        };
        let start = if start < all.len() { start } else { 0 };
        let page = all
            .iter()
            .skip(start)
            .take(size)
            .filter_map(|at| snapshot.creatures.get(*at))
            .map(|c| ResultRow::of(c, false))
            .collect();
        (page, start, all.len())
    }

    pub fn missing_rows(&self, key: &str) -> usize {
        let Some(draft) = self.draft.as_ref() else {
            return 0;
        };
        let Some(index) = draft.slot_index(key) else {
            return 0;
        };
        let slot = &draft.setup.roster[index];
        draft
            .setup
            .roster
            .iter()
            .filter(|other| other.creature == slot.creature)
            .count()
    }

    pub fn replace_row(&mut self, key: &str, creature: Uuid, all: bool) {
        let Encounters {
            snapshot,
            draft,
            expanded,
            ..
        } = self;
        let (Some(snapshot), Some(draft)) = (snapshot.as_ref(), draft.as_mut()) else {
            return;
        };
        let Some(selected) = draft.slot_index(key) else {
            return;
        };
        draft.replace_missing(selected, creature, all, snapshot);
        draft.keep_sides();
        *expanded = None;
    }

    pub fn unused_creatures(&self, ctx: &StateContext) -> Vec<UnusedCreature> {
        let Some(ranked) = self.search_ranked.as_ref() else {
            return Vec::new();
        };
        if ranked.as_typed > 0 || self.search.trim().is_empty() {
            return Vec::new();
        }
        let Some(index) = ctx.get(crate::requests::LINK_INDEX) else {
            return Vec::new();
        };
        let query = self.search.to_lowercase();
        if hidden_duplicates(&index, &query) {
            return Vec::new();
        }
        let parsed = Query::parse(&query);
        index
            .unused_creatures_kept(ctx, "encounter_creature_search", &parsed.words)
            .iter()
            .map(|(package, entry, name, owner)| UnusedCreature {
                package: *package,
                name: name.clone(),
                entry: *entry,
                words: format!("{name} is in {owner}, which this campaign does not use."),
            })
            .collect()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ChoiceOwner {
    root: std::path::PathBuf,
}

design::results::result_scope!(ChoiceOwner, root: std::path::Path);

pub(super) struct Chosen {
    owner: ChoiceOwner,
    name: String,
    made: crate::content_workspace::Made,
}

impl design::results::Kept for Chosen {
    type Owner = ChoiceOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> ChoiceOwner {
        self.owner.clone()
    }
}

impl Chosen {
    pub(super) fn act(&self) -> &splat_campaign::file_batch::FileAct<Option<String>, String> {
        self.made.act()
    }
}

impl Encounters {
    pub fn choose_entry(
        &mut self,
        ctx: &StateContext,
        active: &Campaign,
        campaigns: &Campaigns,
        package: Uuid,
        entry: Uuid,
    ) {
        let choice = match campaigns.choose_in_campaign(active.id, package, Some(entry)) {
            Ok(write) => crate::content_workspace::Made::choice(write),
            Err(error) => return self.act_failed(error),
        };
        let name = self
            .unused_creatures(ctx)
            .into_iter()
            .find(|item| item.package == package && item.entry == entry)
            .map_or_else(|| "This creature".to_owned(), |item| item.name);
        self.package_choices.record(Chosen {
            owner: ChoiceOwner {
                root: active.path.clone(),
            },
            name,
            made: choice,
        });
        self.error = None;
        self.saved = true;
    }

    pub(super) fn choice_line<'f>(
        &self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
    ) {
        if let Some(shown) = self.package_choices.newest_first(root).next() {
            messages.kept(shown.outcome(frame, |choice| {
                design::outcome::Said::new(crate::sentence!(
                    "{} is now chosen for this campaign.",
                    choice.name
                ))
                .undo(
                    crate::library::PACKAGE_CHOICE_UNDO.pressed_as(FooterPress::UndoPackageChoice),
                )
                .into()
            }));
        }
    }

    pub(super) fn undo_package_choice(
        &mut self,
        active: &Campaign,
        campaigns: &Campaigns,
        ticket: design::results::Ticket,
    ) {
        use crate::content_workspace::MadeRefusal;
        use design::results::ByTicket;
        match self
            .package_choices
            .undo(&ticket, &active.path)
            .apply(|choice| choice.made.undo(campaigns))
        {
            Ok((_, ())) => {
                self.error = None;
                self.saved = true;
            }
            Err(ByTicket::Failed(MadeRefusal::Changed(error))) => {
                self.package_choices
                    .files_changed(&design::results::FileEvent::Reload, Chosen::act);
                self.act_failed(error);
            }
            Err(ByTicket::Failed(MadeRefusal::Retry(error))) => self.act_failed(error),
            Err(ByTicket::Gone) => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DuplicateRepair {
    pub warning: String,
    pub files: Vec<(
        crate::content_workspace::DuplicateCopy,
        String,
        Option<String>,
    )>,
}

impl Encounters {
    pub fn duplicate_repairs(&self, ctx: &StateContext) -> Vec<DuplicateRepair> {
        let Some(index) = ctx.get(crate::requests::LINK_INDEX) else {
            return Vec::new();
        };
        if index.campaign.is_none() {
            return Vec::new();
        }
        let query = self.search.to_lowercase();
        let mut seen = std::collections::BTreeSet::new();
        let mut repairs = Vec::new();
        for item in &index.items {
            if !item.entry.name.to_lowercase().contains(&query)
                || !(item.entry.kind == "creature"
                    || (item.entry.kind == "world" && crate::world::fights(&item.entry)))
            {
                continue;
            }
            let Some(copies) = index.duplicate_copies(item) else {
                continue;
            };
            if !seen.insert(copies.first().map(|copy| copy.path())) {
                continue;
            }
            let users: Vec<String> = index
                .items
                .iter()
                .filter(|other| {
                    other.entry.kind == "encounter"
                        && crate::library::encounter_uses_entry(&other.entry, &item.entry)
                })
                .map(|other| other.entry.name.clone())
                .collect();
            let noun = crate::world::IdentityNoun::of(&item.entry);
            let file = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
            let files = copies
                .iter()
                .enumerate()
                .map(|(position, copy)| {
                    let help = copies
                        .iter()
                        .find(|other| *other != copy)
                        .filter(|_| !users.is_empty())
                        .map(|remaining| {
                            crate::world::duplicate_consequence(
                                crate::world::KeptBy::Encounters(&users),
                                &file(remaining.path()),
                                position == 0,
                            )
                            .as_str()
                            .to_owned()
                        });
                    (
                        copy.clone(),
                        crate::world::separate_choice(noun, &file(copy.path())).label(),
                        help,
                    )
                })
                .collect();
            repairs.push(DuplicateRepair {
                warning: crate::design::outcome::Fault::cause(&crate::world::DuplicateIdentity(
                    noun,
                ))
                .as_str()
                .to_owned(),
                files,
            });
        }
        repairs
    }

    pub fn separate_copy(
        &mut self,
        ctx: &StateContext,
        active: &Campaign,
        copy: &crate::content_workspace::DuplicateCopy,
    ) {
        let path = copy.path();
        match crate::world::new_identity(&self.world_texts, active, copy) {
            Ok((change, note)) => {
                note_identity_changed(ctx);
                self.end_separation_failure(&active.path, path);
                self.separations.record(Separation::new(
                    active.path.clone(),
                    note,
                    SeparatedNote {
                        change: Arc::new(IdentityChange(change)),
                        path: path.to_owned(),
                    },
                ));
            }
            Err(error) => {
                self.separation_error = Some(SeparationFailure {
                    root: active.path.clone(),
                    path: path.to_owned(),
                    words: error,
                });
            }
        }
    }
}

fn hidden_duplicates(index: &crate::lookup::ContentIndex, query: &str) -> bool {
    index.campaign.is_some()
        && index.items.iter().any(|item| {
            item.entry.name.to_lowercase().contains(query)
                && (item.entry.kind == "creature"
                    || (item.entry.kind == "world" && crate::world::fights(&item.entry)))
                && index.duplicate_copies(item).is_some()
        })
}
