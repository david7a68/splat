//! Work that is not in its file: the one list behind the rail, the campaign switcher, the close
//! prompt and the local drafts.
mod settings;

use crate::design::{Color, Status, colors, icons};
use crate::gui::{SplatRoot, pages};
use crate::sessions::page::{CampaignForm, CloseWork as Session, NotTonight};
use crate::world::{self, Reader, texts::Place};
use crate::{Page, Splat, StateContext, encounter_run::Phase, timeline::RunState};
pub(crate) use settings::SettingsForm;
use splat_content::recovery::key;
use splat_party::combat_sync::UNSENT_SHEET_CHANGES;
use std::rc::Rc;
use uuid::Uuid;

pub(crate) type Lines = Vec<(String, CloseWork)>;

/// What closing does to the work.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Effect {
    Edit,
    Job,
    Party,
    Sheet,
    Sync { loses: bool },
    Run,
    Warning,
}

#[derive(Clone, Copy)]
enum Save {
    Library,
    Session(Session),
}

/// One piece of unsaved work, and the way back to it.
#[derive(Clone)]
pub(crate) struct CloseWork {
    pub place: Option<&'static str>,
    open: Rc<dyn Fn(&mut SplatRoot)>,
    /// The local draft that also holds it.
    draft: Option<&'static str>,
    note: Option<(Place, Uuid)>,
    pub effect: Effect,
    save: Option<Save>,
    pub remedy: Option<String>,
    id: Option<String>,
}

impl PartialEq for CloseWork {
    fn eq(&self, other: &Self) -> bool {
        (self.place, self.note, &self.remedy, &self.id)
            == (other.place, other.note, &other.remedy, &other.id)
    }
}

impl CloseWork {
    fn new(
        place: &'static str,
        draft: impl Into<Option<&'static str>>,
        open: impl Fn(&mut SplatRoot) + 'static,
    ) -> Self {
        Self {
            place: Some(place),
            open: Rc::new(open),
            draft: draft.into(),
            note: None,
            effect: Effect::Edit,
            save: None,
            remedy: None,
            id: None,
        }
    }

    /// A draft that no editor on screen shows. `owner` keeps equal labels apart.
    pub(crate) fn local(
        place: &'static str,
        key: &'static str,
        owner: String,
        open: impl Fn(&mut SplatRoot) + 'static,
    ) -> Self {
        Self {
            id: Some(format!("{key}:{owner}")),
            ..Self::new(place, key, open)
        }
    }

    pub(crate) fn page(page: Page, draft: impl Into<Option<&'static str>>) -> Self {
        Self::new(page.name(), draft, move |root| root.app.page = page)
    }

    fn stay(effect: Effect) -> Self {
        Self {
            place: None,
            effect,
            ..Self::new("", None, |_| {})
        }
    }

    pub(crate) fn review(self, reason: &'static str) -> Self {
        self.remedy(Some(reason.to_owned()))
    }

    fn remedy(self, remedy: Option<String>) -> Self {
        Self { remedy, ..self }
    }

    fn effect(self, effect: Effect) -> Self {
        Self { effect, ..self }
    }

    fn saves(self, save: Save) -> Self {
        Self {
            save: Some(save),
            ..self
        }
    }

    pub(crate) fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn credential(&self) -> bool {
        self.draft.is_none() && self.place == Some(Page::Settings.name())
    }

    /// This can parse the whole note: only the close prompt asks.
    pub(crate) fn can_save(&self, app: &Splat) -> bool {
        match self.save {
            Some(Save::Library) => app.library.can_save_and_close(),
            Some(Save::Session(item)) => app.sessions.can_save_on_close(item),
            None => false,
        }
    }

    pub(crate) fn loses_on_close(&self, saved_party: bool) -> bool {
        match self.effect {
            Effect::Job | Effect::Party => false,
            Effect::Sheet => !saved_party,
            Effect::Sync { loses } => loses,
            Effect::Edit | Effect::Run | Effect::Warning => true,
        }
    }

    /// Whether the local draft `key` holds this work. World and Lookup share one store for a
    /// note's text; each keeps its own fields.
    fn is_in(&self, app: &Splat, key: &str) -> bool {
        match self.note {
            Some((place, id)) if app.world_notes.texts().unsaved_at(id, place) => {
                key == key::WORLD_TEXT
            }
            _ => self.draft.is_some_and(|name| matches_key(name, key)),
        }
    }

    /// A switch saves this form once more before it leaves the campaign.
    fn parked(&self, app: &Splat) -> bool {
        let file = app.recovery.campaign.as_ref().filter(|file| file.saved());
        file.zip(self.draft)
            .is_some_and(|(file, key)| file.drafts.is_open(key))
    }
}

pub(crate) fn resume(root: &mut SplatRoot, work: &CloseWork) {
    (work.open)(root);
}

pub(crate) fn matches_key(name: &str, key: &str) -> bool {
    key == name || (name.ends_with('/') && key.starts_with(name))
}

/// A form with values that no file holds.
struct Form {
    word: &'static str,
    reason: &'static str,
    ways: Lines,
}

/// One line in the rail. More than one way on makes it a menu.
pub(crate) struct RailLine {
    pub icon: &'static str,
    pub word: String,
    pub color: Color,
    pub hint: String,
    pub ways: Lines,
}

impl RailLine {
    pub(crate) fn is_draft(&self) -> bool {
        self.icon == icons::DRAFT
    }

    fn draft(word: impl Into<String>, ways: Lines) -> Self {
        let word = word.into();
        Self {
            icon: icons::DRAFT,
            hint: match &*ways {
                [_] => format!("{word}. Return to your edits."),
                _ => format!("{word}. Choose one to return to."),
            },
            color: colors().document.unsaved,
            word,
            ways,
        }
    }

    fn resume(word: &str, work: CloseWork) -> Self {
        Self::draft(word, vec![(format!("Resume {word}"), work)])
    }

    fn state(status: Status<'static>, hint: String, work: CloseWork) -> Self {
        Self {
            icon: status.icon,
            word: status.word.to_owned(),
            color: status.color,
            hint,
            ways: vec![(status.word.to_owned(), work)],
        }
    }

    fn review(status: Status<'static>, page: Page, work: CloseWork) -> Self {
        let hint = format!("{}. Open {} to review it.", status.word, page.name());
        Self::state(status, hint, work)
    }
}

fn library() -> CloseWork {
    CloseWork::new("Library", key::LIBRARY_SOURCE, |root| {
        root.app.page = Page::Library;
        root.app.library.refocus_draft();
    })
    .saves(Save::Library)
}

fn session(item: Session) -> CloseWork {
    let draft = match item {
        Session::Form(_) => Some(key::SESSION_FORM),
        Session::NewTemplate => None,
        Session::Scene => Some(key::SESSION_SCENES),
        Session::Note => Some(key::SESSION_NOTE),
        Session::Template => Some(key::TEMPLATE_BODY),
    };
    let mut work = CloseWork::new(Page::Sessions.name(), draft, move |root| {
        root.app.page = Page::Sessions;
        root.app.sessions.keep_editing(item);
        root.pages.sessions.focus_template = root.app.sessions.gv_templates_shown();
    })
    .saves(Save::Session(item));
    if let Session::Form(owner) = item {
        work.id = Some(format!("session-form-{owner:?}"));
    }
    work
}

fn timeline() -> CloseWork {
    CloseWork::page(Page::Timeline, key::TIMELINE_FAILED)
}

fn character() -> CloseWork {
    CloseWork::page(Page::Party, key::PARTY_CHARACTER)
}

fn sheets() -> CloseWork {
    CloseWork::new(Page::Party.name(), None, pages::party::review_changes).effect(Effect::Sheet)
}

fn encounter() -> CloseWork {
    CloseWork::new(Page::Encounters.name(), key::ENCOUNTERS, |root| {
        let app = &mut root.app;
        if app.encounters.group_open_in_plan() {
            app.page = Page::Sessions;
            app.sessions.show_group_plan();
        } else {
            app.page = Page::Encounters;
            app.encounters.refocus_draft();
        }
    })
}

fn campaign_repair(path: &str) -> CloseWork {
    let path = path.to_owned();
    let owner = path.clone();
    CloseWork::local(
        Page::Campaign.name(),
        key::PACKAGE_REPAIRS,
        owner,
        move |root| {
            let mut held = root.app.campaign_content.dirty_repairs();
            if held.any(|held| held == path) {
                drop(held);
                root.app
                    .open_tab(crate::PageTab::Campaign(crate::CampaignTab::Packages));
                root.pages.campaigns.repairs_open.insert(path.clone());
                root.pages.campaigns.focus_repair = Some(path.clone());
            }
        },
    )
}

fn world_repair(path: &str) -> CloseWork {
    let path = path.to_owned();
    let owner = path.clone();
    CloseWork::local(Page::World.name(), key::WORLD_REPAIRS, owner, move |root| {
        let app = &mut root.app;
        if let Some(campaign) = app.campaigns.active_campaign()
            && app.world_page.dirty_repairs().any(|held| held == path)
        {
            app.page = Page::World;
            app.world_page.press_repair(&campaign, &path);
        }
    })
}

fn sync_conflict(owner: crate::party::SheetOwner) -> CloseWork {
    CloseWork::new(Page::Party.name(), None, move |root| {
        if root.app.party.unconfirmed() {
            return pages::party::review_changes(root);
        }
        root.app.page = Page::Party;
        if root.app.party.can_open(owner) {
            root.app.party.choose(owner.character.to_string());
            pages::party::show_selected(root);
            root.app.party.wants_combat_sync = root.app.party.by_hand.form.is_none();
        }
    })
}

impl Splat {
    /// Each editor restores the drafts it can show, then writes its work over them. An editor
    /// that restores forms comes before one that can flush the same file.
    pub(crate) fn collect_drafts(&mut self, pages: &mut pages::States, ctx: &StateContext) {
        if let Some(file) = &mut self.recovery.global {
            self.processing.recover(&mut file.drafts);
        }
        if let Some(file) = self.recovery.active_or_global_mut() {
            let drafts = &mut file.drafts;
            self.library.recover(drafts, &self.campaigns);
            self.copy_drafts
                .recover(&mut self.copy_dialog, drafts, &self.campaigns, ctx);
        }
        let (Some(file), Some(campaign)) = (
            &mut self.recovery.campaign,
            self.campaigns.active_campaign(),
        ) else {
            return;
        };
        let drafts = &mut file.drafts;
        if drafts.campaign() != Some(campaign.id) {
            return;
        }
        self.sessions.recover(drafts);
        self.timeline.recover(drafts);
        self.world_page
            .recover(drafts, &campaign, self.lookup.index().as_deref());
        pages.world.recover_threads(drafts, campaign.id);
        self.lookup.recover(drafts);
        pages.editor_drafts.recover(drafts);
        self.campaign_content.recover(drafts);
        self.encounters.recover_settings(drafts);
        pages.encounters.recover(&mut self.encounters, drafts);
        if let Some(run) = self.encounters.run_mut() {
            run.recover(drafts);
        }
        self.party.recover(drafts);
        pages.screen.recover(drafts);
        self.trackers.recover(drafts);
    }

    pub(crate) fn flush_for_close(&mut self) {
        self.sessions.flush();
        self.world_notes.texts().flush_for_close();
        self.timeline.save();
    }

    fn forms(&self) -> Vec<Form> {
        let mut forms = Vec::new();
        for form in self.sessions.campaign_forms() {
            let (word, reason, ways) = match form {
                CampaignForm::Session(_) => (
                    "Session draft",
                    "Finish the session details before changing campaigns.",
                    self.session_forms(),
                ),
                CampaignForm::Template => (
                    "Template draft",
                    "Finish the new template before changing campaigns.",
                    vec![(
                        "Resume Template draft".into(),
                        session(Session::NewTemplate),
                    )],
                ),
                CampaignForm::Scene => (
                    "Scene draft",
                    "Finish the new scene before changing campaigns.",
                    vec![("Resume Scene draft".into(), session(Session::Scene))],
                ),
            };
            forms.push(Form { word, reason, ways });
        }
        if self.party.by_hand.dirty() {
            let ways = vec![("Resume Character draft".to_owned(), character())];
            let reason = "Save or discard the character before changing campaigns.";
            forms.push(Form {
                word: "Character draft",
                reason,
                ways,
            });
        }
        let library = self.library_forms().into_iter();
        forms.extend(library.map(|(word, reason, work)| {
            let ways = vec![(format!("Resume {word}"), work)];
            Form { word, reason, ways }
        }));
        forms
    }

    /// The Library's new package and new entry: word, reason, and way back.
    pub(crate) fn library_forms(&self) -> Vec<(&'static str, &'static str, CloseWork)> {
        let form = |open: fn(&mut crate::library::Library)| {
            CloseWork::new("Library", key::LIBRARY_FORMS, move |root| {
                root.app.page = Page::Library;
                open(&mut root.app.library);
            })
        };
        let mut forms = Vec::new();
        if self.library.package_draft() {
            let open = form(|library| {
                if !library.forms().0 {
                    library.toggle_package_form();
                }
            });
            let reason = "Finish the package form before changing campaigns.";
            forms.push(("Package draft", reason, open));
        }
        if self.library.entry_draft() {
            let reason = "Finish the new entry before changing campaigns.";
            forms.push((
                "Entry draft",
                reason,
                form(crate::library::Library::open_new_entry),
            ));
        }
        forms
    }

    fn session_forms(&self) -> Lines {
        let forms = self.sessions.form_drafts();
        forms
            .map(|(owner, label)| (format!("Resume {label}"), session(Session::Form(owner))))
            .collect()
    }

    /// Why the campaign must stay open. `switching` also counts work that the campaign list can
    /// carry through a move.
    pub(crate) fn campaign_lock(&self, switching: bool) -> Option<&'static str> {
        if let Some(run) = self.encounters.run() {
            return Some(match run.state().phase {
                Phase::Running => crate::campaigns::PAUSE_TO_SWITCH,
                _ => crate::campaigns::CLOSE_TO_SWITCH,
            });
        }
        let (sessions, party) = (&self.sessions, &self.party);
        let waits = [
            (
                sessions.recording(),
                "Stop the recording to change campaigns.",
            ),
            (
                sessions.processing(),
                "Wait for processing to finish, or cancel it, to change campaigns.",
            ),
            (
                self.campaign_content.applying(),
                "Wait until Apply has finished.",
            ),
            (
                party.unconfirmed() && self.recovery.campaign.is_none(),
                "Review your sheet changes in Party before changing campaigns. Splat cannot keep a local copy.",
            ),
            (
                party.reader.inventory.writing(),
                "Wait for D&D Beyond to confirm the inventory change before changing campaigns.",
            ),
            (
                party.sheet_actions().next().is_some(),
                "Wait for D&D Beyond to confirm the sheet action before changing campaigns.",
            ),
            (
                self.rests.waiting(),
                "Wait for D&D Beyond to answer the rest to change campaigns.",
            ),
            (
                sessions.busy_with_edit(),
                "Resolve the unsaved session file to change campaigns.",
            ),
            (
                self.timeline.not_saved(),
                "Resolve the unsaved Timeline file to change campaigns.",
            ),
        ];
        if let Some((_, reason)) = waits.into_iter().find(|(waits, _)| *waits) {
            return Some(reason);
        }
        let held = self.forms().into_iter().find(|form| {
            let mut works = form.ways.iter().map(|(_, work)| work);
            if switching {
                !works.all(|work| work.parked(self))
            } else {
                !works.any(|work| matches!(work.save, Some(Save::Session(_))))
            }
        });
        if let Some(form) = held {
            return Some(form.reason);
        }
        let changed = self.library.dirty()
            || self.world_page.dirty()
            || self.world_page.has_generated()
            || self.lookup.generated_name().is_some()
            || READERS
                .iter()
                .any(|reader| (reader.of)(self).has_unsaved_edits())
            || self.campaign_content.dirty()
            || self.encounters.draft_dirty()
            || switching
                && (sessions.holds_files()
                    || self.timeline.unsaved()
                    || self.encounters.settings_unsaved()
                    || self.encounters.edited_folder().is_some()
                    || self.encounters.has_staged());
        changed.then_some("Save or discard your changes to change campaigns.")
    }

    /// The notes with unsaved edits, by reader: `Reed Ferry · World`.
    fn world_edits(&self) -> impl Iterator<Item = (&'static str, String, CloseWork)> {
        READERS.iter().flat_map(|reader| {
            let mut edits = (reader.of)(self).unsaved_edits_in(reader.place);
            // A field and the text can hold different names after a rename.
            let mut seen = std::collections::HashSet::new();
            edits.retain(|(id, _)| seen.insert(*id));
            edits.into_iter().map(move |(id, name)| {
                let work = CloseWork::new(reader.name, reader.draft, move |root| {
                    (reader.open)(root, id)
                });
                let note = Some((reader.place, id));
                (reader.name, name, CloseWork { note, ..work })
            })
        })
    }

    /// Generated characters that no note holds: the name, its reader, and the way to its card.
    fn npcs(&self) -> impl Iterator<Item = (&str, &'static str, CloseWork)> {
        let world = self.world_page.held_npc().map(|name| {
            let work = CloseWork::new("World", key::WORLD_NPC, |root| {
                root.app.page = Page::World;
                root.app.world_page.open_held();
            });
            (name, "World", work)
        });
        let lookup = self.lookup.generated_name().map(|name| {
            let work = CloseWork::new("Lookup", key::LOOKUP_NPC, |root| {
                root.app.notes_give_way();
                root.app.lookup.show_generated();
            });
            (name, "Lookup", work)
        });
        world.into_iter().chain(lookup)
    }

    fn settings_forms(&self) -> impl Iterator<Item = SettingsForm> {
        SettingsForm::ALL
            .into_iter()
            .filter(|form| form.unsaved(self))
    }

    pub(crate) fn rail_lines(&self) -> Vec<RailLine> {
        let c = colors();
        let mut lines: Vec<_> = self
            .forms()
            .into_iter()
            .map(|form| RailLine::draft(form.word, form.ways))
            .collect();
        let party = &self.party;
        if party.unconfirmed() && !party.connected() && !party.sync_stopped {
            let ways = vec![(REVIEW_SHEETS.to_owned(), sheets())];
            lines.push(RailLine {
                hint: "Review unsent sheet changes in Party".to_owned(),
                ..RailLine::draft(UNSENT_SHEET_CHANGES, ways)
            });
        }
        let edits = self.world_edits();
        let edits: Lines = edits
            .map(|(reader, name, work)| (format!("{name} · {reader}"), work))
            .collect();
        if !edits.is_empty() {
            let mut line = RailLine::draft("World draft", edits);
            if let [(_, work)] = &*line.ways {
                let place = work.place.unwrap_or_default();
                line.hint = format!("Resume editing the note in {place}.");
            }
            lines.push(line);
        }
        if self.library.dirty() {
            lines.push(RailLine::resume("Library draft", library()));
        }
        let repairs = self.campaign_content.dirty_repairs();
        let repairs: Lines = repairs
            .map(|path| (path.to_owned(), campaign_repair(path)))
            .collect();
        if let [(path, _)] = &*repairs {
            let file = path.rsplit('/').next().unwrap_or_default();
            lines.push(RailLine::draft(format!("Repair draft · {file}"), repairs));
        } else if !repairs.is_empty() {
            lines.push(RailLine::draft("Repair drafts", repairs));
        }
        let repairs = self.world_page.dirty_repairs();
        let repairs: Lines = repairs
            .map(|path| (path.to_owned(), world_repair(path)))
            .collect();
        if !repairs.is_empty() {
            lines.push(RailLine::draft("World repair draft", repairs));
        }
        let npcs = self.npcs();
        let npcs: Lines = npcs
            .map(|(name, place, work)| (format!("{name} · {place}"), work))
            .collect();
        if !npcs.is_empty() {
            lines.push(RailLine::draft(world::UNSAVED_NPC, npcs));
        }
        if self.encounters.encounter_dirty() {
            lines.push(RailLine::resume(self.encounters.draft_word(), encounter()));
        }
        if self.encounters.creature_dirty() {
            lines.push(RailLine::resume(
                crate::encounters::CREATURE_DRAFT,
                encounter(),
            ));
        }
        let settings = self.settings_forms();
        lines.extend(settings.map(|form| RailLine::resume(form.draft_word(), form.work())));

        let warning = |word, color| Status {
            icon: icons::WARN,
            word,
            color,
        };
        if self.sessions.folder_missing() {
            let status = warning("Session folder not found", c.result.warning);
            let work = CloseWork::page(Page::Sessions, None);
            lines.push(RailLine::review(status, Page::Sessions, work));
        }
        if self.timeline.unreadable().is_some() {
            let status = Status {
                icon: icons::ERROR,
                word: "Timeline not readable",
                color: c.document.invalid,
            };
            lines.push(RailLine::review(status, Page::Timeline, timeline()));
        }
        let fight = self.timeline.open_fight.as_ref();
        if self.old_session && fight.is_some_and(|fact| !matches!(fact.state, RunState::Ended(_))) {
            let work = CloseWork::page(Page::Sessions, None);
            lines.push(RailLine::review(NotTonight::rail(), Page::Sessions, work));
        }
        if party.sync_stopped {
            let hint = crate::party::SyncStopped::hover().to_owned();
            let work = CloseWork::new(Page::Party.name(), None, |root| {
                if root.app.party.unconfirmed() {
                    return pages::party::review_changes(root);
                }
                root.app.party.wants_combat_sync = true;
                root.app.page = Page::Party;
            });
            lines.push(RailLine::state(
                crate::party::SyncStopped::rail(),
                hint,
                work,
            ));
        }
        if let Some(owner) = party.conflicted_sheet() {
            let word = match party.unconfirmed() {
                true => UNSENT_SHEET_CHANGES,
                false => "Combat sync conflict",
            };
            let hint = "Review conflicting sheet changes in Party.".to_owned();
            let status = warning(word, c.sync.conflict);
            lines.push(RailLine::state(status, hint, sync_conflict(owner)));
        }
        for (owner, status, word, hint) in self.sessions.attention_files() {
            let status = Status { word, ..status };
            let hint = format!("{hint}. Open it in Session.");
            lines.push(RailLine::state(status, hint, session(owner)));
        }
        if let Some(status) = self.timeline.attention_status() {
            let hint = format!("{}. Open Timeline to review the file.", status.word);
            let word = self.timeline.rail_word();
            lines.push(RailLine::state(Status { word, ..status }, hint, timeline()));
        }
        lines
    }

    /// Every way back to unsaved work, for the switcher and the rail's menu of local drafts.
    pub(crate) fn ways_back(&mut self, pages: &pages::States) -> Lines {
        let mut ways = Lines::new();
        if self.encounters.has_run() {
            let work = CloseWork::page(Page::Run, None);
            ways.push((crate::encounters::BACK_TO_FIGHT.to_owned(), work));
        }
        let lines = self.rail_lines().into_iter();
        ways.extend(lines.filter(RailLine::is_draft).flat_map(|line| line.ways));
        ways.extend(self.session_forms());
        if self.party.unconfirmed() {
            ways.push((REVIEW_SHEETS.to_owned(), sheets()));
        }
        for (owner, draft) in self.sessions.edited_files() {
            if draft.unsaved() {
                let kind = match owner {
                    Session::Template => "Template",
                    _ => "Notes",
                };
                let file = draft.path.file_stem().unwrap_or_default().to_string_lossy();
                ways.push((format!("{kind} · {file}"), session(owner)));
            }
        }
        if self.timeline.unsaved() || self.timeline.not_saved() {
            ways.push(("Timeline".to_owned(), timeline()));
        }
        ways.extend(self.local_drafts(pages, false));
        let mut seen = Vec::new();
        ways.retain(|(label, work)| {
            let key = (label.clone(), work.id.clone());
            let new = !seen.contains(&key);
            seen.push(key);
            new
        });
        ways
    }

    /// What closing now would end, in the order in which the prompt shows it.
    fn close_rows(&self) -> Lines {
        let mut rows = Lines::new();
        if let Some((name, owner)) = self.library.draft_place() {
            let line = format!("\u{201c}{name}\u{201d} in {owner} has unsaved changes.");
            rows.push((line, library()));
        }
        for form in SettingsForm::ALL {
            if form == SettingsForm::Recording
                && let Some(words) = self.processing.key_close_warning()
            {
                // No local draft holds a credential.
                let work = form.work();
                rows.push((
                    words,
                    CloseWork {
                        draft: None,
                        ..work
                    },
                ));
            }
            rows.extend(form.close_line(self).map(|line| (line, form.work())));
        }
        if let Some(path) = self.campaign_content.dirty_repairs().next() {
            let line = format!("The repair of {path} has unsaved changes.");
            rows.push((line, campaign_repair(path)));
        }
        if self.world_page.dirty()
            && let Some(path) = self.world_page.dirty_repairs().next()
        {
            let line = "A World note repair has unsaved changes.".to_owned();
            rows.push((line, world_repair(path)));
        }
        rows.extend(self.npcs().map(|(name, _, work)| {
            let line = format!("The generated NPC \u{201c}{name}\u{201d} is not saved.");
            (line, work)
        }));
        rows.extend(self.world_edits().map(|(_, name, work)| {
            (
                format!("Edits to \u{201c}{name}\u{201d} are not saved."),
                work,
            )
        }));
        let name = self.encounters.draft_name().unwrap_or_default();
        if self.encounters.encounter_dirty() {
            let kind = self.encounters.draft_kind();
            let line = format!("{kind} \u{201c}{name}\u{201d} has unsaved changes.");
            rows.push((line, encounter()));
        }
        if self.encounters.creature_dirty() {
            let line = format!("A creature in \u{201c}{name}\u{201d} has unsaved changes.");
            rows.push((line, encounter()));
        }
        self.close_run(&mut rows);
        self.close_party(&mut rows);
        let sessions = self.sessions.close_items().into_iter();
        rows.extend(sessions.map(|(line, item, remedy)| (line, session(item).remedy(remedy))));
        if self.timeline.not_saved() {
            rows.push(("The timeline is not saved.".to_owned(), timeline()));
        }
        if self.sessions.recording() {
            let line = "Closing stops the recording. What is recorded so far is kept.";
            rows.push((line.to_owned(), CloseWork::stay(Effect::Job)));
        }
        if self.sessions.processing() {
            let line = "Closing stops processing. What is done is kept. Continue processing goes on from there.";
            rows.push((line.to_owned(), CloseWork::stay(Effect::Job)));
        }
        rows
    }

    fn close_run(&self, rows: &mut Lines) {
        let Some(run) = self.encounters.run() else {
            return;
        };
        let to_run = |effect| CloseWork::page(Page::Run, None).effect(effect);
        if run.pending_sync() {
            let loss = run.sync_loss();
            let loses = loss.is_some();
            let conflict = !loses && run.strip().conflict.is_some();
            let advice = run.conflict_advice(false).filter(|_| conflict);
            let mut words: Vec<_> = loss.into_iter().collect();
            words.extend(advice.map(str::to_owned));
            let kept = run.sync_names(|sync| sync.unconfirmed() && !sync.unsent_only_here());
            if !kept.is_empty() && advice.is_none() {
                let names = kept.join(", ");
                words.push(format!("D&D Beyond has not confirmed changes to {names}."));
            }
            let actions = run.sync_names(|sync| sync.awaiting_action());
            if !actions.is_empty() {
                words.push(unconfirmed_action(&actions.join(", ")));
            }
            rows.push((words.join(" "), to_run(Effect::Sync { loses })));
        }
        if let Some(name) = self.encounters.run_not_saved() {
            let mut words = format!("Run \u{201c}{name}\u{201d} could not be saved.");
            if let Some(problem) = run.save_problem() {
                words.push(' ');
                words.push_str(&problem);
            }
            rows.push((words, to_run(Effect::Run)));
        }
    }

    fn close_party(&self, rows: &mut Lines) {
        let party = &self.party;
        let waiting = || CloseWork::page(Page::Party, None).effect(Effect::Party);
        if party.by_hand.dirty() {
            let line = "A character on the Party page has unsaved changes.";
            rows.push((line.to_owned(), character()));
        }
        if party.reader.inventory.writing() {
            let line = "D&D Beyond has not confirmed the party inventory change. If you close now, check the inventory before trying again.";
            rows.push((line.to_owned(), waiting()));
        }
        for name in party.sheet_actions() {
            rows.push((unconfirmed_action(&name.to_string()), waiting()));
        }
        for sheet in party.pending_sheets() {
            let line = format!("{} · {}.", sheet.name, sheet.values.join(" · "));
            rows.push((line, sheets().remedy(Some(sheet.advice.to_owned()))));
        }
    }

    /// The close rows that no verified local draft covers, and each draft file that failed.
    pub(crate) fn unsaved_items(&self) -> Lines {
        let mut items = self.close_rows();
        items.extend(self.recovery.at_risk.iter().cloned());
        for file in self.recovery.files() {
            let drafts = &file.drafts;
            let holds = |work: &CloseWork| drafts.open_keys().any(|key| work.is_in(self, key));
            if file.saved() {
                items.retain(|(_, work)| !holds(work));
            } else if let Some((error, writing)) = file.failure() {
                let named = |key| items.iter().any(|(_, work)| work.is_in(self, key));
                let unnamed = drafts.open_keys().next().is_none() || !drafts.open_keys().all(named);
                if (drafts.changed() || writing) && unnamed || drafts.invalid() {
                    items.push((error.to_owned(), CloseWork::stay(Effect::Warning)));
                }
            }
        }
        items
    }

    /// Save what the prompt named. Every row must be able to save before the first file changes.
    pub(crate) fn save_for_close(&mut self, saved: &mut Vec<String>) -> bool {
        let items = self.unsaved_items();
        if items.is_empty() || !items.iter().all(|(_, work)| work.can_save(self)) {
            return false;
        }
        let saves: Vec<_> = items.iter().filter_map(|(_, work)| work.save).collect();
        if saves.iter().any(|save| matches!(save, Save::Library)) && !self.library.save_for_close()
        {
            return false;
        }
        let mut sessions = saves.iter().filter_map(|save| match save {
            Save::Session(item) => Some(item),
            Save::Library => None,
        });
        if sessions.clone().next().is_none() {
            return true;
        }
        let details = sessions.any(|item| matches!(item, Session::Form(_)));
        let files = self.sessions.edited_files();
        let files = files.filter(|(_, draft)| draft.unsaved());
        let pending: Vec<_> = files.map(|(_, draft)| draft.path.clone()).collect();
        let done = self.sessions.save_for_close(details, &self.timeline);
        for (_, draft) in self.sessions.edited_files() {
            if !draft.unsaved() && pending.contains(&draft.path) {
                let name = draft.path.file_name().unwrap_or_default();
                saved.push(name.to_string_lossy().into_owned());
            }
        }
        done
    }

    /// Whether World note `id` has unsaved work in either reader.
    pub(crate) fn world_note_unsaved(&self, id: Uuid) -> bool {
        let mut readers = READERS.iter();
        readers.any(|reader| (reader.of)(self).unsaved_in(id, reader.place))
    }
}

const REVIEW_SHEETS: &str = "Review sheet changes";

fn unconfirmed_action(names: &str) -> String {
    format!(
        "D&D Beyond has not confirmed the sheet action for {names}. If you close now, check the sheet before trying again."
    )
}

struct NoteReader {
    of: fn(&Splat) -> &Reader,
    name: &'static str,
    place: Place,
    draft: &'static str,
    open: fn(&mut SplatRoot, Uuid),
}

const READERS: &[NoteReader] = &[
    NoteReader {
        of: |app| &app.world_page.reader,
        name: "World",
        place: Place::World,
        draft: key::WORLD_READER,
        open: |root, id| {
            root.app.page = Page::World;
            root.app.world_page.press_note(id);
        },
    },
    NoteReader {
        of: |app| &app.lookup.reader,
        name: "Lookup",
        place: Place::Lookup,
        draft: key::LOOKUP_READER,
        open: |root, id| root.app.open_in_lookup(id),
    },
];

#[cfg(test)]
mod tests;
