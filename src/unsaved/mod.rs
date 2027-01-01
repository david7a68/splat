//! Work that is not in its file: the one list behind the drafts menu in the rail, the campaign
//! switcher and the close prompt.
mod local;
mod settings;

use crate::design::{Status, colors, icons};
use crate::gui::{SplatRoot, pages};
use crate::library::Library;
use crate::sessions::page::CloseWork as Session;
use crate::world::{Reader, texts::Place};
use crate::{
    Page, PageTab, SettingsTab, Splat, StateContext,
    encounter_run::{Participant, Phase},
};
pub(crate) use settings::{API_KEY, SettingsForm};
use splat_content::recovery::key;
use splat_party::combat_sync::{SyncState, UNSENT_SHEET_CHANGES};
use std::rc::Rc;
use uuid::Uuid;

/// A file warning and its waiting draft lead to the same place. A page
/// without a live editor still needs the keyboard for its own commands.
#[derive(Clone)]
pub(crate) enum Open {
    Page(Page),
    Work(Rc<dyn Fn(&mut SplatRoot)>),
}

impl Open {
    pub(crate) fn show(
        &self,
        root: &mut SplatRoot,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<SplatRoot>,
    ) {
        match self {
            Self::Page(page) => {
                root.show_page(*page, cx);
                window.focus(&root.focus, cx);
            }
            Self::Work(open) => open(root),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Edit,
    /// Values that wait for D&D Beyond.
    Sheet,
    Run,
    Job,
}

/// Why the campaign stays while its draft file takes no copy.
pub(crate) const NOT_COPIED: &str = "Save your drafts before changing campaigns.";

/// What the work does to a change of the campaign.
#[derive(Clone, Copy, PartialEq)]
enum Lock {
    /// Splat writes this text by itself, and at once before a change.
    Writes,
    Never,
    /// The campaign stays open. Its folder can still change.
    Switch,
    /// A local draft can hold it. It stays with its campaign.
    Copy,
    Always,
}

#[derive(Clone, Copy)]
enum Save {
    Library,
    Recording,
    Session(Session),
}

/// One piece of unsaved work: what it is, where it leads, and what a close does to it.
#[derive(Clone)]
pub(crate) struct Work {
    /// Names the row for the keyboard. Two rows can have the same words.
    pub key: String,
    /// The name of the work, or nothing for a row that is in no menu. `label` adds the page.
    pub name: String,
    /// The words of the close prompt, or nothing when a close loses nothing.
    pub line: String,
    pub advice: String,
    /// A separate link when the explanation itself should stay plain text.
    pub review: Option<String>,
    /// Where the row leads, or nothing.
    pub place: &'static str,
    pub kind: Kind,
    pub loses: bool,
    /// Splat tried to write the file and could not.
    pub stuck: bool,
    open: Open,
    campaign: Option<Uuid>,
    /// The local draft that holds this work.
    draft: &'static str,
    save: Option<Save>,
    lock: Lock,
}

impl PartialEq for Work {
    fn eq(&self, other: &Self) -> bool {
        let shown = |work: &Self| (work.campaign, work.loses);
        (
            &self.key,
            &self.line,
            &self.advice,
            &self.review,
            shown(self),
        ) == (
            &other.key,
            &other.line,
            &other.advice,
            &other.review,
            shown(other),
        )
    }
}

impl Work {
    /// `open` puts this work on screen, also with another editor or a closed field there. A row
    /// takes no page: a page alone can show other work.
    fn new(
        key: impl Into<String>,
        name: impl Into<String>,
        place: &'static str,
        open: impl Fn(&mut SplatRoot) + 'static,
    ) -> Self {
        Self::at(key, name, place, Open::Work(Rc::new(open)))
    }

    fn at(
        key: impl Into<String>,
        name: impl Into<String>,
        place: &'static str,
        open: Open,
    ) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            line: String::new(),
            advice: String::new(),
            review: None,
            place,
            kind: Kind::Edit,
            loses: true,
            stuck: false,
            open,
            campaign: None,
            draft: "",
            save: None,
            lock: Lock::Never,
        }
    }

    /// The close link names the same form as the drafts menu, including its fallback name.
    fn form(
        key: &str,
        name: &str,
        place: &'static str,
        draft: &'static str,
        open: impl Fn(&mut SplatRoot) + 'static,
    ) -> Self {
        Self {
            line: format!("“{name}” in {place} has unsaved changes."),
            draft,
            lock: Lock::Copy,
            ..Self::new(key, name, place, open)
        }
    }

    /// The menu and the prompt can outlive the campaign that supplied a row.
    pub(crate) fn open(
        &self,
        root: &mut SplatRoot,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<SplatRoot>,
    ) {
        if root.app.campaigns.active_id() == self.campaign {
            self.open.show(root, window, cx);
        }
    }

    /// The words of a menu: the name of the work, then the page that has it.
    pub(crate) fn label(&self) -> String {
        match self.kind == Kind::Run || self.name == self.place {
            true => self.name.clone(),
            false => format!("{} · {}", self.name, self.place),
        }
    }

    /// This can parse the whole note: only the close prompt asks.
    pub(crate) fn can_save(&self, app: &Splat) -> bool {
        match self.save {
            Some(Save::Library) => app.library.can_save_and_close(),
            Some(Save::Recording) => app.processing.can_save_on_close(),
            Some(Save::Session(item)) => app.sessions.can_save_on_close(item),
            None => false,
        }
    }

    /// The rows of a menu. Text that Splat writes by itself needs nothing from the DM.
    fn listed(&self) -> bool {
        !self.name.is_empty() && self.lock != Lock::Writes
    }

    /// Unfinished work that waits for the DM.
    pub(crate) fn waits(&self) -> bool {
        self.listed() && self.kind == Kind::Edit
    }

    /// A job may block closing without depending on a draft file.
    pub(crate) fn draft_at_risk(&self, app: &Splat) -> bool {
        !self.draft.is_empty()
            && !self.line.is_empty()
            && app
                .recovery
                .file_of(self.draft)
                .is_some_and(crate::recovery::File::at_risk)
    }

    fn is_in(&self, key: &str) -> bool {
        matches_key(self.draft, key)
    }
}

pub(crate) fn matches_key(name: &str, key: &str) -> bool {
    key == name || (name.ends_with('/') && key.starts_with(name))
}

/// `of`: the key of the participant that the row names.
fn show_run(root: &mut SplatRoot, of: Option<&str>) {
    if of.is_some() {
        pages::run::review_conflict(root, of);
    }
    root.app.close_panels();
    root.app.page = Page::Run;
}

fn unconfirmed_action(names: &str) -> String {
    format!(
        "D&D Beyond has not confirmed the sheet action for {names}. If you close now, check the sheet before trying again."
    )
}

impl Splat {
    /// One act writes many files of the campaign now.
    pub(crate) fn writes_campaign(&self) -> bool {
        self.campaign_content.applying() || self.sessions.using_old_notes()
    }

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
        self.world_page.recover(drafts, &campaign);
        pages.canvas.recover_text(drafts, campaign.id);
        pages.world.recover_threads(drafts, campaign.id);
        self.lookup.recover(drafts);
        pages.editor_drafts.recover(drafts);
        self.campaign_content.recover(drafts);
        self.encounters.recover_settings(drafts);
        self.encounters.recover(drafts);
        if let Some(run) = self.encounters.run_mut() {
            run.recover(drafts);
        }
        self.party.recover(drafts);
        pages.screen.recover(drafts);
        self.trackers.recover(drafts);
        self.tracker_forms.recover(drafts);
    }

    /// The part of [`Self::collect_drafts`] that brings back a rest form, for a new form that would
    /// take its place.
    pub(crate) fn recover_rests(&mut self) {
        let campaign = self.campaigns.active_id();
        let drafts = self.recovery.drafts_mut();
        let Some(drafts) = drafts.filter(|drafts| drafts.campaign() == campaign) else {
            return;
        };
        if let Some(run) = self.encounters.run_mut() {
            run.recover(drafts);
        }
        self.party.recover(drafts);
    }

    /// Write the text that Splat saves by itself, before a close or a change of the campaign.
    pub(crate) fn save_texts(&mut self) {
        self.readers().into_iter().for_each(Reader::save_fields);
        self.sessions.flush();
        self.world_notes.flush_for_close();
        self.timeline.save();
    }

    /// Why the campaign must stay open. `switching` also counts work that a change of the
    /// campaign's folder or link carries along.
    pub(crate) fn campaign_lock(&self, switching: bool) -> Option<&'static str> {
        if let Some(run) = self.encounters.run() {
            return Some(match (&run.state().phase, switching) {
                (Phase::Running, true) => "Pause the fight to change campaigns.",
                (_, true) => "Close the fight to change campaigns.",
                (Phase::Running, false) => {
                    "Pause the fight to change the folder, the session folder or the link."
                }
                _ => "Close the fight to change the folder, the session folder or the link.",
            });
        }
        let (sessions, party) = (&self.sessions, &self.party);
        let beyond = party.reader.inventory.writing()
            || party.sheet_actions().next().is_some()
            || self.rests.waiting();
        if sessions.recording() {
            return Some("Stop the recording to change campaigns.");
        } else if sessions.processing() {
            return Some("Wait for processing to finish, or cancel it, to change campaigns.");
        } else if self.campaign_content.applying() {
            return Some("Wait until Apply has finished.");
        } else if sessions.using_old_notes() {
            return Some("Wait until the notes are saved to change campaigns.");
        } else if party.unconfirmed() && self.recovery.campaign.is_none() {
            return Some(
                "Review your sheet changes in Party before changing campaigns. Splat cannot keep a local copy.",
            );
        } else if beyond {
            return Some(
                "Wait for D&D Beyond to confirm your sheet and inventory changes before changing campaigns.",
            );
        } else if self.timeline.not_saved() {
            return Some("Save the Timeline to change campaigns.");
        } else if sessions.busy_with_edit() {
            return Some("Resolve the file that is not saved to change campaigns.");
        }
        let mut works = self.editors().into_iter();
        // A draft that waits in the Library knows its campaign or package by id, so a new name,
        // session folder or link of the campaign leaves it in its place.
        let held = switching && self.library.left_drafts().next().is_some()
            || works.any(|work| self.holds(&work, switching));
        held.then_some("Save or discard your changes to change campaigns.")
    }

    /// The draft file of this work takes copies.
    fn copies(&self, work: &Work) -> bool {
        let file = self.recovery.file_of(work.draft);
        file.is_some_and(|file| file.failure().is_none())
    }

    fn holds(&self, work: &Work, switching: bool) -> bool {
        match work.lock {
            Lock::Writes | Lock::Never => false,
            Lock::Switch => switching,
            Lock::Copy => !self.copies(work),
            Lock::Always => true,
        }
    }

    /// A row of the locked switcher: what the DM can finish to open another campaign.
    pub(crate) fn keeps_campaign(&self, work: &Work) -> bool {
        let job = work.kind != Kind::Edit;
        let stays = !work.draft.is_empty() && !self.copies(work);
        work.listed() && (job || stays || self.holds(work, true))
    }

    /// After `save_texts` and a checkpoint: the text is in its files, and each form that a local
    /// draft can hold is in the file that owns it.
    pub(crate) fn work_is_safe(&self) -> bool {
        self.editors().iter().all(|work| match work.lock {
            Lock::Writes => false,
            Lock::Copy => {
                let file = self.recovery.file_of(work.draft);
                file.is_some_and(|file| file.saved() && file.drafts.is_open(work.draft))
            }
            _ => true,
        })
    }

    /// The work of each editor, in the order of the close prompt.
    pub(crate) fn editors(&self) -> Vec<Work> {
        let mut rows = Vec::new();
        self.library_work(&mut rows);
        settings::work(self, &mut rows);
        self.world_work(&mut rows);
        self.encounter_work(&mut rows);
        self.party_work(&mut rows);
        self.session_work(&mut rows);
        let campaign = self.campaigns.active_id();
        rows.iter_mut().for_each(|row| row.campaign = campaign);
        rows
    }

    fn library_work(&self, rows: &mut Vec<Work>) {
        if let Some((name, owner)) = self.library.draft_place() {
            let open = |root: &mut SplatRoot| {
                root.app.page = Page::Library;
                root.app.library.refocus_draft();
            };
            let save = self.library.save_state();
            rows.push(Work {
                stuck: save.failed || save.conflict,
                line: format!("“{name}” in {owner} has unsaved changes."),
                draft: key::LIBRARY_SOURCE,
                save: Some(Save::Library),
                lock: Lock::Always,
                ..Work::new("library", name, "Library", open)
            });
        }
        let mut form = |held: bool, kind: &str, name, open: fn(&mut Library)| {
            let open = move |root: &mut SplatRoot| {
                root.app.page = Page::Library;
                open(&mut root.app.library);
            };
            rows.extend(held.then(|| Work::form(kind, name, "Library", key::LIBRARY_FORMS, open)));
        };
        let (library, package) = (&self.library, self.library.package.shown_name());
        form(library.package_draft(), "package", package, |library| {
            library.open_package_form(match library.package.path.is_empty() {
                true => crate::library::PackageFocus::Name,
                false => crate::library::PackageFocus::Folder,
            });
        });
        let (entry, open) = (library.new_entry.shown_name(), Library::open_new_entry);
        form(library.entry_draft(), "entry", entry, open);
    }

    fn world_work(&self, rows: &mut Vec<Work>) {
        for path in self.world_page.dirty_repairs() {
            let held = path.to_owned();
            let open = move |root: &mut SplatRoot| {
                let app = &mut root.app;
                if let Some(campaign) = app.campaigns.active_campaign()
                    && app.world_page.dirty_repairs().any(|path| path == held)
                {
                    app.page = Page::World;
                    app.world_page.press_repair(&campaign, &held);
                }
            };
            rows.push(Work {
                line: format!("The repair of “{path}” has unsaved changes."),
                draft: key::WORLD_REPAIRS,
                lock: Lock::Always,
                ..Work::new(path, path, "World", open)
            });
        }
        let mut npc = |name: Option<&str>, place, draft, open: fn(&mut SplatRoot)| {
            let name = name.map(|name| crate::design::short_name(name, "New NPC"));
            rows.extend(name.map(|name| Work {
                line: format!("The generated NPC “{name}” is not saved."),
                draft,
                lock: Lock::Always,
                ..Work::new(draft, name, place, open)
            }));
        };
        let held = self.world_page.held_npc();
        npc(held, "World", key::WORLD_NPC, |root| {
            root.app.page = Page::World;
            root.app.world_page.open_held();
        });
        let generated = self.lookup.generated().map(|npc| npc.name.as_str());
        npc(generated, "Lookup", key::LOOKUP_NPC, |root| {
            root.app.notes_give_way();
            root.app.lookup.show_generated();
        });
        self.note_work(Place::World, rows);
        self.note_work(Place::Lookup, rows);
    }

    fn note_work(&self, place: Place, rows: &mut Vec<Work>) {
        let (name, reader, fields) = match place {
            Place::World => ("World", &self.world_page.reader, key::WORLD_READER),
            Place::Lookup => ("Lookup", &self.lookup.reader, key::LOOKUP_READER),
        };
        let mut edits = reader.unsaved_edits_in(place);
        // A field and the text can hold different names after a rename.
        let mut seen = std::collections::HashSet::new();
        edits.retain(|(id, _)| seen.insert(*id));
        let index = self.lookup.index();
        let path = |id| {
            let index = index.as_ref()?;
            let path = &index.items[index.position(id)?].entry.path;
            Some(path.trim_end_matches(".md").to_owned())
        };
        let start = rows.len();
        rows.extend(edits.iter().map(|&(id, ref called)| {
            let twin = edits.iter().filter(|(_, other)| other == called).count() > 1;
            let title = twin.then(|| path(id)).flatten();
            let title = title.unwrap_or_else(|| called.clone());
            let open = move |root: &mut SplatRoot| match place {
                Place::World => {
                    root.app.page = Page::World;
                    root.app.world_page.press_note(id);
                }
                Place::Lookup => root.app.open_in_lookup(id),
            };
            let key = format!("{name}-{id}");
            let stuck = reader.texts().stuck_at(id, place) || reader.field_stuck(id);
            Work {
                line: format!("Edits to “{title}” are not saved."),
                // World and Lookup share one store for a note's text; each keeps its fields.
                draft: match reader.texts().unsaved_at(id, place) {
                    true => key::WORLD_TEXT,
                    false => fields,
                },
                stuck,
                lock: match stuck || reader.field_waits(id) {
                    true => Lock::Always,
                    false => Lock::Writes,
                },
                ..Work::new(key, title, name, open)
            }
        }));
        rows[start..].sort_by(|a, b| a.name.cmp(&b.name));
    }

    fn encounter_work(&self, rows: &mut Vec<Work>) {
        let page = &self.encounters;
        for editor in page.editors().filter(|open| open.kept()) {
            let Some(id) = editor.id() else { continue };
            let name = editor.title().unwrap_or_default().1;
            let label = page.editor_label(editor).expect("an editor");
            let shown = label.as_str();
            let (kind, unnamed) = match editor.group {
                Some(_) => ("Group", "Untitled group"),
                None => ("Encounter", "Untitled encounter"),
            };
            let label = if name.trim().is_empty() && shown == crate::encounters::shown_name(&name) {
                unnamed
            } else {
                shown
            };
            let open = move |root: &mut SplatRoot| {
                let app = &mut root.app;
                app.page = Page::Encounters;
                app.encounters.resume_draft(id);
            };
            rows.push(Work {
                stuck: editor.not_saved(),
                line: format!("{kind} “{shown}” has unsaved changes."),
                draft: key::ENCOUNTERS,
                lock: Lock::Copy,
                ..Work::new(
                    format!("encounter:{id}"),
                    label,
                    Page::Encounters.name(),
                    open,
                )
            });
        }
        let Some(run) = page.run() else {
            return;
        };
        let back = crate::encounters::BACK_TO_FIGHT;
        rows.push(Work {
            kind: Kind::Run,
            ..Work::new("run", back, Page::Run.name(), |root| {
                root.app.page = Page::Run;
            })
        });
        let row = |kind, loses, line: String, of: Option<&Participant>| {
            let of = of.map(|p| p.key.clone());
            let key = format!("{line}{}", of.as_deref().unwrap_or_default());
            let open = move |root: &mut SplatRoot| show_run(root, of.as_deref());
            Work {
                line,
                kind,
                loses,
                ..Work::new(key, "", Page::Run.name(), open)
            }
        };
        if let Some(loss) = run.sync_loss() {
            let mut lost = run.synced(|sync| !sync.unsent_group_names().is_empty());
            rows.push(row(Kind::Sheet, true, loss, lost.next()));
        }
        for p in run.synced(|sync| sync.state() == SyncState::Conflict) {
            let name = p.shown_name();
            let line = format!("{name} has values that differ from the sheet.");
            rows.push(Work {
                advice: crate::encounter_run::view::CONFLICT_ADVICE.to_owned(),
                review: Some(format!("Review {name}")),
                ..row(Kind::Sheet, false, line, Some(p))
            });
        }
        let kept = run.sync_names(|sync| {
            sync.unconfirmed() && !sync.unsent_only_here() && sync.state() != SyncState::Conflict
        });
        if !kept.is_empty() {
            let names = kept.join(", ");
            let line = format!("D&D Beyond has not confirmed changes to {names}.");
            rows.push(row(Kind::Sheet, false, line, None));
        }
        let actions = run.sync_names(|sync| sync.awaiting_action());
        if !actions.is_empty() {
            let line = unconfirmed_action(&actions.join(", "));
            rows.push(row(Kind::Sheet, false, line, None));
        }
        if let Some(name) = page.run_not_saved() {
            let problem = run.save_problem().unwrap_or_default();
            let acts = run.unsaved_acts();
            let line = format!("Run “{name}” could not be saved. {problem} You can lose {acts}.");
            rows.push(row(Kind::Run, true, line, None));
        }
    }

    fn party_work(&self, rows: &mut Vec<Work>) {
        let (party, place) = (&self.party, Page::Party.name());
        let editing = party.by_hand.dirty();
        if editing {
            rows.push(Work::form(
                "character",
                party.by_hand.shown_name(),
                place,
                key::PARTY_CHARACTER,
                |root| {
                    pages::party::uncover(root);
                    root.app.page = Page::Party;
                },
            ));
        }
        if let Some(name) = party.by_hand.held_name() {
            let new = splat_party::members::NEW_CHARACTER;
            let label = match name.trim() {
                "" => new.to_owned(),
                name => format!("{new} · {name}"),
            };
            let mut held = Work::form("held-character", &label, place, key::PARTY_HELD, |root| {
                root.app.page = Page::Party;
                pages::party::show_held(root);
            });
            if editing {
                held.advice = "Finish editing the saved character first.".to_owned();
            }
            rows.push(held);
        }
        let mut waits = |line: String, open: fn(&mut SplatRoot)| {
            rows.push(Work {
                line: line.clone(),
                kind: Kind::Sheet,
                loses: false,
                ..Work::new(line, "", place, open)
            });
        };
        if party.reader.inventory.writing() {
            let line = "D&D Beyond has not confirmed the party inventory change. If you close now, check the inventory before trying again.";
            waits(line.to_owned(), |root| {
                pages::party::uncover(root);
                root.app.page = Page::Party;
                root.app.open_party_inventory();
            });
        }
        for name in party.sheet_actions() {
            waits(unconfirmed_action(&name), |root| {
                pages::party::uncover(root);
                root.app.page = Page::Party;
            });
        }
        let kept = self.recovery.campaign_saved();
        rows.extend(party.pending_sheets().map(|sheet| {
            let (key, open) = (format!("{:?}", sheet.owner), pages::party::review_changes);
            let name = format!("{} · Sheet changes", sheet.name);
            Work {
                line: format!("{} · {}.", sheet.name, sheet.values.join(" · ")),
                advice: sheet.advice.to_owned(),
                draft: key::PARTY_SHEET_EDITS,
                kind: Kind::Sheet,
                loses: !kept,
                ..Work::new(key, name, place, open)
            }
        }));
    }

    fn session_work(&self, rows: &mut Vec<Work>) {
        let sessions = self.sessions.unsaved_work().into_iter();
        rows.extend(sessions.map(|(item, name, line, advice)| {
            let mut files = self.sessions.edited_files();
            let stuck = files.any(|(of, draft)| of == item && draft.locks());
            let file = if stuck { Lock::Always } else { Lock::Writes };
            let (draft, lock, place) = match item {
                Session::Form(_) => (key::SESSION_FORM, Lock::Copy, "Session"),
                Session::Scene(_) => (key::SESSION_SCENES, Lock::Copy, "Session"),
                Session::Note => (key::SESSION_NOTE, file, "Session"),
                Session::Template => (key::TEMPLATE_BODY, file, "Templates"),
            };
            let open = move |root: &mut SplatRoot| open_session(root, item);
            let lost = matches!(item, Session::Scene(id) if self.sessions.lost_scene(id).is_some());
            let name = local::review_label(lost, &name);
            Work {
                line,
                advice,
                draft,
                stuck,
                save: Some(Save::Session(item)),
                lock,
                ..Work::new(format!("{item:?}"), name, place, open)
            }
        }));
        let failed = self.timeline.not_saved();
        if failed || self.timeline.unsaved() {
            let line = failed.then_some("The timeline is not saved.");
            rows.push(Work {
                line: line.unwrap_or_default().to_owned(),
                draft: key::TIMELINE_FAILED,
                stuck: failed,
                lock: if failed { Lock::Always } else { Lock::Writes },
                ..Work::at(
                    "timeline",
                    "Timeline",
                    Page::Timeline.name(),
                    Open::Page(Page::Timeline),
                )
            });
        }
        let mut job = |line: &str| {
            rows.push(Work {
                line: line.to_owned(),
                kind: Kind::Job,
                loses: false,
                ..Work::new(line, "", "", |_| {})
            });
        };
        if self.sessions.recording() {
            job("Closing stops the recording. What is recorded so far is kept.");
        }
        if let Some(advice) = self.sessions.processing_close_advice() {
            job(advice);
        }
    }

    /// What the rail says needs the DM, each with its reason and its way there.
    pub(crate) fn attention(&self) -> Vec<(Status<'static>, Option<String>, Open)> {
        let c = colors();
        let mut lines: Vec<(_, _, Open)> = Vec::new();
        let status = |icon, word, color| Status { icon, word, color };
        if let Some(why) = self.campaigns.switch_error.as_deref() {
            let hint = format!("{why} Open Settings to review the campaigns.");
            let open = |root: &mut SplatRoot| {
                root.app.open_tab(PageTab::Settings(SettingsTab::Account));
                root.pages.settings.reveal = Some(pages::settings::Reveal::CampaignResults);
            };
            let status = status(icons::ERROR, "Switch failed", c.result.error);
            lines.push((status, Some(hint), Open::Work(Rc::new(open))));
        }
        let history = self.recovery.history.as_ref();
        if let Some(fault) = history.and_then(|history| history.fault()) {
            let hint = format!(
                "{} Saves go on without an earlier version.",
                fault.message()
            );
            let status = status(icons::WARN, "Earlier versions not kept", c.result.warning);
            let open = |root: &mut SplatRoot| {
                root.app.open_tab(PageTab::Settings(SettingsTab::Earlier));
            };
            lines.push((status, Some(hint), Open::Work(Rc::new(open))));
        }
        let trackers = &self.trackers;
        let ledger = trackers.unreadable.as_ref();
        let ledger = ledger.map(|_| format!("{} cannot be read.", crate::trackers::ledger::FILE));
        let fault = if let Some(why) = ledger.or_else(|| trackers.rules.unreadable.clone()) {
            Some(("Trackers not read", why, c.result.error))
        } else {
            let why = || "Some notices may be missing.".to_owned();
            let missing = trackers.due_incomplete();
            missing.then(|| ("Check rules", why(), c.result.warning))
        };
        if let Some((word, why, color)) = fault.filter(|_| trackers.in_play()) {
            let hint = format!("{why} Open Trackers (Ctrl+T).");
            let open = |root: &mut SplatRoot| pages::trackers::show(root, None);
            lines.push((
                status(icons::WARN, word, color),
                Some(hint),
                Open::Work(Rc::new(open)),
            ));
        }
        let mut say = |status, open: Open| lines.push((status, None, open));
        if let Some(word) = self.sessions.folder_word() {
            let status = status(icons::WARN, word, c.result.warning);
            say(status, Open::Page(Page::Sessions));
        }
        if self.timeline.unreadable().is_some() {
            let status = status(icons::ERROR, "Timeline not readable", c.document.invalid);
            say(status, Open::Page(Page::Timeline));
        }
        let party = &self.party;
        if party.sync_stopped {
            let open = |root: &mut SplatRoot| {
                if root.app.party.unconfirmed() {
                    return pages::party::review_changes(root);
                }
                root.app.page = Page::Party;
                pages::party::show_sync(root);
            };
            let paused = status(
                icons::OFFLINE,
                splat_party_page::SYNC_PAUSED,
                c.sync.pending,
            );
            say(paused, Open::Work(Rc::new(open)));
        } else if party.needs_sheet_review() {
            let status = status(icons::WARN, UNSENT_SHEET_CHANGES, c.sync.conflict);
            say(status, Open::Work(Rc::new(pages::party::review_changes)));
        } else if let Some(owner) = party.conflicted_sheet() {
            let open = move |root: &mut SplatRoot| {
                root.app.page = Page::Party;
                if root.app.party.can_open(owner) {
                    root.app.party.choose(owner.character.to_string());
                    pages::party::show_sync(root);
                }
            };
            let status = status(icons::WARN, "Combat sync conflict", c.sync.conflict);
            say(status, Open::Work(Rc::new(open)));
        }
        let files = self.sessions.attention_files();
        for (item, status, word) in files {
            let open = move |root: &mut SplatRoot| open_session(root, item);
            say(Status { word, ..status }, Open::Work(Rc::new(open)));
        }
        if let Some(status) = self.timeline.attention_status() {
            say(status, Open::Page(Page::Timeline));
        }
        lines
    }

    /// Save what the prompt named. Every row must be able to save before the first file changes.
    pub(crate) fn save_for_close(&mut self, items: &[Work]) -> bool {
        if items.is_empty() || !items.iter().all(|work| work.can_save(self)) {
            return false;
        }
        let saves = || items.iter().filter_map(|work| work.save);
        if saves().any(|save| matches!(save, Save::Library)) && !self.library.save_for_close()
            || saves().any(|save| matches!(save, Save::Recording))
                && !self.processing.save_for_close()
        {
            return false;
        }
        if !saves().any(|save| matches!(save, Save::Session(_))) {
            return true;
        }
        let details = saves().any(|save| matches!(save, Save::Session(Session::Form(_))));
        self.sessions.save_for_close(details, &self.timeline)
    }

    pub(crate) fn world_note_unsaved(&self, id: Uuid) -> bool {
        self.world_page.reader.link_draft(id).is_some()
            || self.world_page.reader.unsaved_in(id, Place::World)
            || self.lookup.reader.unsaved_in(id, Place::Lookup)
    }

    /// The mark of the note's row and title. Text that saves itself in a moment has none.
    pub(crate) fn world_note_marked(&self, id: Uuid) -> bool {
        self.world_page.reader.link_draft(id).is_some()
            || self.world_page.reader.kept_in(id, Place::World)
            || self.lookup.reader.kept_in(id, Place::Lookup)
    }
}

pub(crate) fn open_session(root: &mut SplatRoot, item: Session) {
    if let Session::Scene(id) = item
        && let Some(words) = root.app.sessions.lost_scene(id).map(str::to_owned)
    {
        return root.review_lost_scene(id, words);
    }
    root.app.page = Page::Sessions;
    root.app.sessions.keep_editing(item);
    root.pages.sessions.focus_template = root.app.sessions.gv_templates_shown();
}

impl SplatRoot {
    /// All unsaved work, with the drafts whose editor is not on screen.
    pub(crate) fn unsaved_work(&mut self) -> Vec<Work> {
        let mut rows = self.app.editors();
        let campaign = self.app.campaigns.active_id();
        let local = self.local_drafts().into_iter();
        rows.extend(local.map(|row| Work { campaign, ..row }));
        rows
    }

    /// What a close would end: the work that no verified local draft holds.
    pub(crate) fn unsaved_items(&mut self) -> Vec<Work> {
        let mut items = self.unsaved_work();
        items.retain(|work| !work.line.is_empty());
        for file in self.app.recovery.files() {
            let keys = || file.drafts.open_keys();
            if file.saved() {
                // A local copy protects the words. An unsent sheet still needs a decision.
                items.retain(|work| !work.loses || !keys().any(|key| work.is_in(key)));
            } else if let Some(error) = file.failure().filter(|_| file.at_risk()) {
                let named = |key| items.iter().any(|work| work.is_in(key));
                if keys().next().is_none() || !keys().all(named) {
                    items.push(Work {
                        line: error.to_owned(),
                        ..Work::new(error, "", "", |_| {})
                    });
                }
            }
        }
        items
    }
}

#[cfg(test)]
pub(crate) mod tests;
