//! The drafts that only this computer holds, with no editor on screen.
use super::{Lock, Work, key};
use crate::encounter_run::{Draft, Field, NoteDraft};
use crate::gui::{SplatRoot, pages};
use crate::library::{Library, WaitingSource};
use crate::{Page, Splat, recovery::File};
use splat_content::recovery::Editor;
use uuid::Uuid;

fn local(
    draft: &'static str,
    id: impl std::fmt::Display,
    name: String,
    place: &'static str,
    open: impl Fn(&mut SplatRoot) + 'static,
) -> Work {
    Work {
        line: name.clone(),
        draft,
        ..Work::new(format!("{draft}:{id}"), name, place, open)
    }
}

pub(super) fn review_label(missing: bool, title: &str) -> String {
    match missing {
        true => format!("Review {title}"),
        false => title.to_owned(),
    }
}

fn fight_note(key: String, label: String) -> Work {
    let name = review_label(true, &label);
    local("run/", key.clone(), name, "Run", move |root| {
        root.review_fight_note(key.clone(), label.clone());
    })
}

impl SplatRoot {
    /// The close prompt names a local draft only while its file is at risk.
    pub(super) fn local_drafts(&mut self) -> Vec<Work> {
        let mut rows = self.app.library_drafts();
        self.campaign_drafts(&mut rows);
        let file = self.app.recovery.active_or_global();
        if !file.is_some_and(File::at_risk) {
            rows.iter_mut().for_each(|row| row.line.clear());
        }
        rows
    }

    fn campaign_drafts(&mut self, rows: &mut Vec<Work>) {
        let Self { app, pages, .. } = self;
        let Some(campaign) = app.campaigns.active_id() else {
            return;
        };
        let file = app.recovery.campaign.as_ref();
        let unticked = file.is_some_and(|file| file.drafts.is_open(key::TRACKER_CHOICES));
        app.fight_drafts(rows);
        if app.world_page.has_answers() {
            let open = |root: &mut SplatRoot| {
                let app = &mut root.app;
                if app.world_page.has_answers() {
                    app.close_panels();
                    app.world_page
                        .open_view(crate::world::page::View::Questions);
                    app.page = Page::World;
                }
            };
            let name = "Unfinished answers".to_owned();
            rows.push(local(key::WORLD_ANSWER, "", name, "World", open));
        }
        let open = app.world_page.new_form();
        let open = open.filter(|form| app.page != Page::World && form.touched());
        if let Some(form) = app.world_page.held_form().or(open) {
            let name = form.title().to_owned();
            rows.push(local(key::WORLD_FORM, "", name, "World", |root| {
                root.app.world_page.open_held_form();
                root.app.page = Page::World;
            }));
        }
        let forms = app.tracker_forms.drafts.iter().filter(|form| form.dirty());
        rows.extend(forms.map(|form| {
            let (owner, name) = (form.owner(), form.title().to_owned());
            let open = {
                let owner = owner.clone();
                move |root: &mut SplatRoot| pages::trackers::resume_draft(root, &owner)
            };
            local(key::TRACKER_FORMS, owner, name, "Trackers", open)
        }));
        if unticked {
            let open = |root: &mut SplatRoot| {
                let notice = root.app.trackers.first_unticked();
                pages::trackers::show(root, notice);
            };
            let name = "Changes left unchecked".to_owned();
            rows.push(local(key::TRACKER_CHOICES, "", name, "Trackers", open));
        }
        let index = app.lookup.index();
        for card in pages.canvas.text_drafts(campaign) {
            let (board, id) = (card.board.clone(), card.id.clone());
            let title = crate::design::short_name(&card.words, "Empty card");
            let key = format!("{board}/{id}");
            let name = format!("Text card · {board} · {title}");
            let work = local(key::CANVAS_TEXT, key, name, "World", move |root| {
                pages::canvas::State::review_text(root, &board, &id);
            });
            // The open card saves itself. Another one has words that its file did not take.
            let stuck = !pages.canvas.saves_itself(card);
            let lock = if stuck { work.lock } else { Lock::Writes };
            rows.push(Work {
                stuck,
                lock,
                ..work
            });
        }
        for draft in pages.world.thread_drafts(campaign) {
            let (_, entry, session) = draft;
            let note = index
                .as_ref()
                .and_then(|index| Some(index.shown_name(index.position(entry)?)));
            let missing = note.is_none();
            let note = note.unwrap_or_else(|| format!("Missing World note {entry}"));
            let owner = app
                .sessions
                .gv_labeled_note(session)
                .map(|(_, label)| label)
                .unwrap_or_else(|| format!("Missing session {session}"));
            let title = format!("Thread · {note} · {owner}");
            let id = format!("{missing}-{entry}-{session}");
            let label = review_label(missing, &title);
            rows.push(local(key::WORLD_THREADS, id, label, "World", move |root| {
                pages::world::State::resume_thread(root, draft, title.clone());
            }));
        }
        for held in pages.editor_drafts.held(campaign) {
            let (host, draft) = (held.host, held.label);
            let (place, name) = (host.place(), host.name(app));
            let title = match name.as_deref() {
                None => format!("{draft} · Not found"),
                Some("") => draft,
                Some(name) => format!("{draft} · {name}"),
            };
            let missing = held.name.is_none() && name.is_none();
            let name = name.unwrap_or_default();
            let id = format!("{missing}-{host:?}-{:?}", held.name);
            let draft = match held.name {
                Some(_) => key::ENTRY_NAMES,
                None => key::SLASH_NPCS,
            };
            let label = review_label(missing, &title);
            rows.push(local(draft, id, label, place, move |root| {
                if missing {
                    return root.review_npc(campaign, host.clone(), title.clone());
                }
                if let Some((kind, task)) = &held.name {
                    let key = (host.clone(), kind.clone(), task.clone());
                    let drafts = &root.pages.editor_drafts;
                    drafts.request_name(campaign, key, title.clone());
                    root.app.close_panels();
                } else {
                    root.pages.editor_drafts.show_npc(campaign, &host);
                }
                host.open(&mut root.app, &name);
            }));
        }
        let fields = pages.screen.draft_fields(campaign, &app.screen);
        rows.extend(fields.map(|(field, title, why)| {
            let label = review_label(why.is_some(), &title);
            let id = format!("{}-{field:?}", why.is_some());
            let open = move |root: &mut SplatRoot| {
                pages::screen::resume_draft(root, campaign, &field, title.clone(), why);
            };
            let work = local(key::SCREEN_SETTINGS, id, label, "DM screen", open);
            let advice = why.unwrap_or_default().to_owned();
            Work { advice, ..work }
        }));
    }

    fn review_fight_note(&mut self, key: String, label: String) {
        let Some(seen) = self.app.fight_note(&key) else {
            return;
        };
        let why = "The note was not added. You can copy it without continuing the fight.";
        self.review_draft(key.clone(), label, why, seen.1.clone(), move |root| {
            let app = &mut root.app;
            if app.fight_note(&key).as_ref() != Some(&seen) {
                return None;
            }
            let drafts = app.recovery.drafts_mut()?;
            if let Some(run) = app
                .encounters
                .run_mut()
                .filter(|run| run.note_owner(&key).is_some())
            {
                run.discard_note(&key, drafts)?;
            } else {
                let editor = Editor::default();
                let (claim, _) = drafts.claim::<NoteDraft>(&editor, key.clone());
                claim.resolved(drafts);
            }
            let (key, seen) = (key.clone(), seen.clone());
            Some(Box::new(move |root| {
                root.app.restore_fight_note(&key, &seen)
            }))
        });
    }

    /// A failed folder scan leaves the local words available to read and copy.
    pub(super) fn review_lost_scene(&mut self, session: Uuid, words: String) {
        let sessions = &self.app.sessions;
        let preview = crate::design::short_name(&words, "New scene");
        let label = match sessions.scene_owner_name(session) {
            Some(name) => format!("Scene · {preview} · {name} · {session}"),
            None => format!("Scene · {preview} · Session {session}"),
        };
        if sessions.folder_missing() {
            let reason =
                "Splat cannot read the session folder. Restore access to resume this draft.";
            return self.review_copy(label, reason, words);
        }
        let reason = "Splat cannot find the session’s note. Restore the note to resume this draft.";
        let seen = words.clone();
        self.review_draft(
            format!("scene-{session}"),
            label,
            reason,
            words,
            move |root| {
                let scene = root.app.sessions.drop_lost_scene(session, &seen)?;
                Some(Box::new(move |root| {
                    root.app.sessions.put_scene_back(scene.clone())
                }))
            },
        );
    }

    fn review_library_source(&mut self, source: WaitingSource) {
        let file = self.app.recovery.active_or_global();
        let Some(saved) = file.and_then(|file| source.read(&file.drafts)) else {
            return;
        };
        let available = source.registered(&self.app.campaigns);
        let reason = match available {
            true => "Finish the open edit to resume this draft.",
            false => "Add the package again in Library to resume this draft.",
        };
        let label = source.label(&self.app.campaigns);
        let (id, words) = (source.key(), saved.all_words());
        self.review_draft(id, label, reason, words, move |root| {
            let drafts = &mut root.app.recovery.active_or_global_mut()?.drafts;
            if source.registered(&root.app.campaigns) != available
                || !source.discard(drafts, &saved)
            {
                return None;
            }
            let (source, saved) = (source.clone(), saved.clone());
            Some(Box::new(move |root| {
                let app = &mut root.app;
                let file = app.recovery.active_or_global_mut();
                let free = file.filter(|file| source.vacant(&file.drafts, &app.library));
                free.map(|file| file.drafts.restore_source(&saved))
                    .is_some()
            }))
        });
    }
}

impl Splat {
    fn fight_drafts(&self, rows: &mut Vec<Work>) {
        if let Some(run) = self.encounters.run() {
            let owner = run.id();
            rows.extend(run.drafts().into_iter().map(|(label, draft)| {
                if let Draft::EndedNote(key) = draft {
                    return fight_note(key, format!("{label} · {}", run.name));
                }
                let field = format!("{draft:?}");
                let open = move |root: &mut SplatRoot| {
                    let app = &mut root.app;
                    if let Some(run) = app.encounters.run_mut().filter(|run| run.id() == owner) {
                        run.review(&draft);
                        app.page = Page::Run;
                        app.close_panels();
                    }
                };
                local("run/", field, label, "Run", open)
            }));
        }
        // Resume a paused fight once for all its fields. Otherwise review each note on its own.
        let fights = self.encounters.saved_files();
        let mut paused = std::collections::BTreeSet::new();
        let Some(file) = &self.recovery.campaign else {
            return;
        };
        let drafts = &file.drafts;
        for key in drafts
            .keys("run/")
            .into_iter()
            .filter(|k| drafts.is_pending(k))
        {
            let Some(id) = key.split('/').nth(1).and_then(|id| id.parse().ok()) else {
                continue;
            };
            if let Some(fight) = fights.unfinished_with_id(id) {
                if !paused.insert(id) {
                    continue;
                }
                let name = format!("{} · Paused fight", fight.encounter);
                let path = fight.path.clone();
                let open = move |root: &mut SplatRoot| {
                    root.app.encounters.show_paused_run(&path);
                    root.app.page = Page::Encounters;
                };
                rows.push(local(
                    "run/",
                    fight.path.display(),
                    name,
                    "Encounters",
                    open,
                ));
            } else if key.ends_with("/note")
                && let Some((_, words)) = drafts.pending::<(&str, &str)>(&key)
            {
                let title = crate::design::start_of(words, 40);
                let owner = fights
                    .with_id(id)
                    .next()
                    .map(|fight| fight.encounter.clone());
                let owner = owner.unwrap_or_else(|| id.to_string());
                rows.push(fight_note(key, format!("note “{title}” · {owner}")));
            }
        }
    }

    fn fight_note(&self, key: &str) -> Option<NoteDraft> {
        self.encounters
            .run()
            .and_then(|run| run.note_draft(key))
            .or_else(|| self.recovery.campaign.as_ref()?.drafts.pending(key))
    }

    fn restore_fight_note(&mut self, key: &str, seen: &NoteDraft) -> bool {
        let Some(drafts) = self.recovery.drafts_mut() else {
            return false;
        };
        if drafts.is_open(key) || drafts.is_pending(key) {
            return false;
        }
        if let Some(run) = self.encounters.run_mut()
            && let Some(p) = run.note_owner(key)
        {
            if run.note_draft(key).is_some() || p.notes != seen.0 {
                return false;
            }
            let row = p.key.clone();
            run.type_in(&row, Field::Note, &seen.1);
        } else {
            let editor = Editor::default();
            let (claim, _) = drafts.claim::<NoteDraft>(&editor, key.to_owned());
            claim.update(drafts, seen);
        }
        true
    }

    /// Library work with no editor: a source that waits for its package, and a paused copy.
    fn library_drafts(&self) -> Vec<Work> {
        let Some(file) = self.recovery.active_or_global() else {
            return Vec::new();
        };
        let scope = file.drafts.campaign();
        let unread = self.library.loaded.is_none();
        let sources = Library::waiting_sources(&file.drafts).map(|source| {
            // The Library takes its draft back when it opens.
            let ready = unread && source.registered(&self.campaigns);
            let label = review_label(!ready, &source.label(&self.campaigns));
            let id = source.key();
            local(
                key::LIBRARY_SOURCE,
                id,
                label,
                "Library",
                move |root| match ready {
                    true => {
                        root.app.library.resume_source(source.clone());
                        root.app.page = Page::Library;
                    }
                    false => root.review_library_source(source.clone()),
                },
            )
        });
        let left = self.library.left_drafts().map(|(file, name, place)| {
            let (id, file) = (format!("{scope:?}:{file:?}"), file.clone());
            let label = format!("{name} in {place}");
            let work = local(key::LIBRARY_SOURCE, id, label, "Library", move |root| {
                root.app.page = Page::Library;
                root.app.library.open_left(&file);
            });
            let lock = Lock::Switch;
            Work { lock, ..work }
        });
        let open = self.copy_dialog.iter().filter(|dialog| dialog.changed());
        let open = open.map(|dialog| {
            let name = format!("Copy · {}", dialog.name);
            local(key::LIBRARY_COPY, "open", name, "Library", |_| {})
        });
        let copies = self.copy_drafts.paused(&self.campaigns).into_iter();
        let copies = copies.map(|(source, label)| {
            let id = format!("{scope:?}:{source}");
            local(key::LIBRARY_COPY, id, label, "Library", move |root| {
                let app = &mut root.app;
                if app.copy_dialog.is_none() {
                    let dialog = app.copy_drafts.resume(&source, &app.campaigns, &root.ctx);
                    app.show_copy_dialog(dialog);
                }
            })
        });
        left.chain(sources).chain(open).chain(copies).collect()
    }
}
