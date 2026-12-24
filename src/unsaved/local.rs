//! The drafts that only this computer holds, with no editor on screen.
use super::{Work, key};
use crate::gui::{SplatRoot, pages};
use crate::library::{Library, WaitingSource};
use crate::{Page, Splat, recovery::File};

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

fn review_label(missing: bool, title: &str) -> String {
    match missing {
        true => format!("Review {title}"),
        false => title.to_owned(),
    }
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
        if let Some(run) = app.encounters.run() {
            let owner = run.id();
            rows.extend(run.draft_locations().map(|(label, field, review)| {
                let open = move |root: &mut SplatRoot| {
                    let app = &mut root.app;
                    if let Some(run) = app.encounters.run_mut().filter(|run| run.id() == owner) {
                        review(run);
                        app.page = Page::Run;
                        app.lookup.open = false;
                        app.sessions.notes_open = false;
                    }
                };
                local("run/", field, format!("Fight · {label}"), "Run", open)
            }));
        }
        if app.world_page.has_answers() {
            let open = |root: &mut SplatRoot| {
                let app = &mut root.app;
                if app.world_page.has_answers() {
                    app.lookup.close();
                    app.sessions.notes_open = false;
                    app.world_page
                        .open_view(crate::world::page::View::Questions);
                    app.page = Page::World;
                }
            };
            let name = "Unfinished answers".to_owned();
            rows.push(local(key::WORLD_ANSWER, "", name, "World", open));
        }
        if let Some(form) = app.world_page.held_form() {
            let name = format!("New note · {}", form.title());
            rows.push(local(key::WORLD_FORM, "", name, "World", |root| {
                root.app.world_page.open_held_form();
                root.app.page = Page::World;
            }));
        }
        if file.is_some_and(|file| file.drafts.is_open(key::TRACKER_FORMS)) {
            let open = |root: &mut SplatRoot| pages::trackers::show(root, None);
            rows.push(local(
                key::TRACKER_FORMS,
                "",
                "Tracker drafts".into(),
                "Trackers",
                open,
            ));
        }
        if unticked {
            let open = |root: &mut SplatRoot| pages::trackers::show(root, None);
            let name = "Trackers · Changes left unchecked".to_owned();
            rows.push(local(key::TRACKER_CHOICES, "", name, "Trackers", open));
        }
        let index = app.lookup.index();
        for card in pages.canvas.text_drafts(campaign) {
            let (board, id) = (card.board.clone(), card.id.clone());
            let title: String = card
                .words
                .lines()
                .next()
                .unwrap_or("Empty card")
                .chars()
                .take(48)
                .collect();
            let key = format!("{board}/{id}");
            let name = format!("Text card · {board} · {title}");
            rows.push(local(key::CANVAS_TEXT, key, name, "World", move |root| {
                pages::canvas::State::review_text(root, &board, &id);
            }));
        }
        for draft in pages.world.thread_drafts(campaign) {
            let (_, entry, session) = draft;
            let item = index
                .as_ref()
                .and_then(|index| Some(&index.items[index.position(entry)?]));
            let title = match item {
                Some(item) => format!("Thread · {}", item.entry.name),
                None => format!("Thread · Missing World note {entry}"),
            };
            let missing = item.is_none();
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
                None => format!("{draft} · {place} · Not found"),
                Some("") => format!("{draft} · {place}"),
                Some(name) if place == "Session" => format!("{draft} · {name}"),
                Some(name) => format!("{draft} · {place} · {name}"),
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
                    root.app.lookup.close();
                    root.app.sessions.notes_open = false;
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
        let (id, words) = (source.key(), saved.words.clone());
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
    /// Library work with no editor: a source that waits for its package, and a paused copy.
    fn library_drafts(&self) -> Vec<Work> {
        let Some(file) = self.recovery.active_or_global() else {
            return Vec::new();
        };
        let scope = file.drafts.campaign();
        let sources = Library::waiting_sources(&file.drafts).map(|source| {
            let label = format!("Review {}", source.label(&self.campaigns));
            let id = source.key();
            local(key::LIBRARY_SOURCE, id, label, "Library", move |root| {
                root.review_library_source(source.clone());
            })
        });
        let left = self.library.left_drafts().map(|(file, name, place)| {
            let (id, file) = (format!("{scope:?}:{file:?}"), file.clone());
            let label = format!("Library draft · {name} in {place}");
            local(key::LIBRARY_SOURCE, id, label, "Library", move |root| {
                root.app.page = Page::Library;
                root.app.library.open_left(&file);
            })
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
