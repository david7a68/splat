//! The drafts that only this computer holds, and the menus that lead back to them.
use super::{SplatRoot, kit, pages};
use crate::library::{Library, WaitingSource};
use crate::unsaved::{CloseWork, Lines, RailLine, resume};
use crate::{Page, Splat};
use gpui::{AnyElement, Context, IntoElement, Window};
use splat_content::recovery::key;

/// One menu item for each way back. A press after a change of campaign does nothing.
pub(super) fn items(ways: Lines, root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<kit::MenuItem> {
    let owner = root.app.campaigns.active_id();
    let item = |(label, work): (String, CloseWork)| {
        let item = match work.id() {
            Some(id) => {
                // A row that changes from Resume to Review is another row for the keyboard.
                let review = work.remedy.is_some();
                kit::MenuItem::keyed(format!("{owner:?}-{review}-{id}"), label)
            }
            None => kit::MenuItem::new(label),
        };
        let item = match &work.remedy {
            Some(reason) => item.detail(reason.clone()),
            None => item,
        };
        item.on_click(kit::clicked(cx, move |root| {
            if root.app.campaigns.active_id() == owner {
                resume(root, &work);
            }
        }))
    };
    ways.into_iter().map(item).collect()
}

/// A menu that lists its ways only while it is open.
fn menu(
    id: &'static str,
    status: kit::Status,
    hint: String,
    window: &Window,
    cx: &Context<SplatRoot>,
    items: impl FnOnce() -> Vec<kit::MenuItem>,
) -> AnyElement {
    let mut menu = kit::StatusMenu::new(id, status).hint(hint);
    if kit::menu::is_open(&id.into(), window, cx) {
        menu = items().into_iter().fold(menu, kit::StatusMenu::item);
    }
    kit::layer::in_window(menu).into_any_element()
}

pub(super) const SAVED_DRAFTS: &str = "rail-saved-drafts";

pub(super) fn saved_drafts(
    root: &mut SplatRoot,
    status: kit::Status,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let hint = "Resume a local draft".to_owned();
    menu(SAVED_DRAFTS, status, hint, window, cx, || {
        let mut ways = root.app.ways_back(&root.pages);
        if root.has_discarded_drafts() {
            let open = SplatRoot::show_discarded_drafts;
            let work = CloseWork::local("", "", "discarded".to_owned(), open);
            ways.push(("Discarded drafts".to_owned(), work));
        }
        let mut items = items(ways, root, cx);
        if items.is_empty() {
            let item = kit::MenuItem::new("Open the original editor to restore its draft");
            items.push(item.blocked(Some("The editor is not open.")));
        }
        items
    })
}

pub(super) fn rail_line(
    line: RailLine,
    root: &SplatRoot,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let color = super::theme::color(line.color);
    let status = kit::Status::new(line.icon, line.word.clone(), color);
    if let [(_, work)] = &*line.ways {
        let work = work.clone();
        let place = work.place.unwrap_or_default();
        return kit::status_link(format!("rail-{}", line.word), status)
            .hint(format!("{}. Open {place}.", line.word))
            .on_click(kit::clicked(cx, move |root| resume(root, &work)))
            .into_any_element();
    }
    // The kit wants a name that lasts for the program: one for each kind of draft with a menu.
    let id = match &*line.word {
        "Session draft" => "rail-session-forms",
        "World draft" => "rail-world-drafts",
        "World repair draft" => "rail-repairs",
        "Repair draft" => "rail-campaign-repairs",
        _ => "rail-npcs",
    };
    let hint = format!("{}. Choose one to open.", line.word);
    let ways = line.ways;
    menu(id, status, hint, window, cx, || items(ways, root, cx))
}

impl Splat {
    /// Drafts whose editor is not on screen. `failed_only` leaves out each file that is safe.
    pub(crate) fn local_drafts(&mut self, pages: &pages::States, failed_only: bool) -> Lines {
        let mut rows = Vec::new();
        let counts = |file: &crate::recovery::File| !failed_only || file.at_risk();
        let forms = |file: &crate::recovery::File| file.drafts.is_open(key::LIBRARY_FORMS);
        if failed_only
            && self
                .recovery
                .files()
                .any(|file| counts(file) && forms(file))
        {
            rows.extend(self.library_forms().flat_map(|form| form.ways));
        }
        rows.extend(self.library_drafts(failed_only));
        let campaign_file = self.recovery.campaign.as_ref();
        let (Some(campaign), true) = (
            self.campaigns.active_id(),
            !failed_only || campaign_file.is_some_and(counts),
        ) else {
            return rows;
        };
        if let Some(run) = self.encounters.run() {
            let owner = run.id();
            for (label, field, review) in run.draft_locations() {
                let open = move |root: &mut SplatRoot| {
                    let app = &mut root.app;
                    if let Some(run) = app.encounters.run_mut().filter(|run| run.id() == owner) {
                        review(run);
                        app.page = Page::Run;
                        app.lookup.open = false;
                        app.sessions.notes_open = false;
                    }
                };
                let work = CloseWork::local("Run", "run/", format!("{owner}-{field}"), open);
                rows.push((format!("Fight · {label}"), work));
            }
        }
        // The rail and the close prompt can outlive the campaign that supplied a row.
        let mut row = |place, key, id: String, label: String, open: Open| {
            let work = CloseWork::local(place, key, id, move |root| {
                if root.app.campaigns.active_id() == Some(campaign) {
                    open(root);
                }
            });
            rows.push((label, work));
        };
        if self.world_page.answer().is_some() {
            let open = |root: &mut SplatRoot| {
                let app = &mut root.app;
                if app.world_page.answer().is_some() {
                    app.lookup.close();
                    app.sessions.notes_open = false;
                    app.world_page
                        .press_check_row(crate::world::page::View::Questions);
                    app.page = Page::World;
                }
            };
            let label = "Unfinished answers".to_owned();
            row(
                "World",
                key::WORLD_ANSWER,
                String::new(),
                label,
                Box::new(open),
            );
        }
        if campaign_file.is_some_and(|file| file.drafts.is_open(key::TRACKER_CHOICES)) {
            let open = |root: &mut SplatRoot| pages::trackers::show(root, None);
            let label = "Trackers · Changes left unchecked".to_owned();
            row(
                "Trackers",
                key::TRACKER_CHOICES,
                String::new(),
                label,
                Box::new(open),
            );
        }
        let index = self.lookup.index();
        let entry_name = |id| {
            let index = index.as_ref()?;
            Some(index.items[index.position(id)?].entry.name.clone())
        };
        for (entry, session) in pages.world.thread_drafts(campaign) {
            let subject = entry_name(entry);
            let missing = subject.is_none();
            let name = subject.unwrap_or_else(|| format!("Missing World note {entry}"));
            let title = format!("Thread · {name} · {}", self.session_name(session));
            let label = review_label(missing, &title);
            let open = move |root: &mut SplatRoot| {
                let key = (campaign, entry, session);
                pages::world::State::resume_thread(root, key, missing, &title);
            };
            let id = format!("{missing}-{entry}-{session}");
            row("World", key::WORLD_THREADS, id, label, Box::new(open));
        }
        for held in pages.editor_drafts.held(campaign) {
            let (host, draft) = (held.host, held.label);
            let (place, name) = self.host_name(&host);
            let title = match &*name {
                "" => format!("{draft} · {place}"),
                _ if place == "Session" => format!("{draft} · {name}"),
                _ => format!("{draft} · {place} · {name}"),
            };
            let missing = held.name.is_none() && !host.available(self);
            let label = review_label(missing, &title);
            let id = format!("{missing}-{host:?}-{:?}", held.name);
            let key = match held.name {
                Some(_) => key::ENTRY_NAMES,
                None => key::SLASH_NPCS,
            };
            let open = move |root: &mut SplatRoot| {
                if missing {
                    root.review_npc(campaign, host.clone(), title.clone());
                    return;
                }
                if let Some((kind, task)) = &held.name {
                    let key = (host.clone(), kind.clone(), task.clone());
                    root.pages
                        .editor_drafts
                        .request_name(campaign, key, title.clone());
                    root.app.lookup.close();
                    root.app.sessions.notes_open = false;
                }
                host.open(&mut root.app, &name);
            };
            row(place, key, id, label, Box::new(open));
        }
        rows.extend(pages.screen.draft_fields(campaign, &self.screen));
        rows
    }

    /// Library work with no editor: a source that waits for its package, and a paused copy.
    fn library_drafts(&self, failed_only: bool) -> Lines {
        let file = self.recovery.active_or_global();
        let Some(file) = file.filter(|file| !failed_only || file.at_risk()) else {
            return Vec::new();
        };
        let scope = file.drafts.campaign();
        let sources = Library::waiting_sources(&file.drafts).map(|source| {
            let label = format!("Review {}", source.label(&self.campaigns));
            let open = {
                let source = source.clone();
                move |root: &mut SplatRoot| root.review_library_source(source.clone())
            };
            let work = CloseWork::local("Library", key::LIBRARY_SOURCE, source.key(), open);
            (label, work)
        });
        let copies = self.copy_drafts.paused(&self.campaigns);
        let copies = copies.into_iter().map(|(source, label)| {
            let id = format!("{scope:?}:{}", source.key());
            let open = move |root: &mut SplatRoot| {
                let app = &mut root.app;
                let file = app.recovery.active_or_global();
                if app.copy_dialog.is_none()
                    && file.is_some_and(|file| file.drafts.campaign() == scope)
                {
                    app.copy_dialog = app.copy_drafts.resume(&source, &app.campaigns, &root.ctx);
                }
            };
            (
                label,
                CloseWork::local("Library", key::LIBRARY_COPY, id, open),
            )
        });
        sources.chain(copies).collect()
    }
}

type Open = Box<dyn Fn(&mut SplatRoot)>;

fn review_label(missing: bool, title: &str) -> String {
    match missing {
        true => format!("Review {title}"),
        false => title.to_owned(),
    }
}

impl SplatRoot {
    fn review_library_source(&mut self, source: WaitingSource) {
        let file = self.app.recovery.active_or_global();
        let Some(saved) = file.and_then(|file| source.read(&file.drafts)) else {
            return;
        };
        let available = source.registered(&self.app.campaigns);
        let reason = match available {
            true => "Finish the open edit to resume this draft.",
            false => "Register the original package in Library to resume this draft.",
        };
        self.review_draft(
            super::DraftId::Library(source.key()),
            source.label(&self.app.campaigns),
            reason.into(),
            saved.words().to_owned(),
            move |root| {
                let drafts = &mut root.app.recovery.active_or_global_mut()?.drafts;
                if source.registered(&root.app.campaigns) != available
                    || !source.discard(drafts, &saved)
                {
                    return None;
                }
                let (waiting, saved) = (source.clone(), saved.clone());
                Some(super::DiscardedDraft::new(
                    move |app, _| {
                        let file = app.recovery.active_or_global();
                        file.is_some_and(|file| waiting.vacant(&file.drafts, &app.library))
                    },
                    move |app, _| {
                        let file = app.recovery.active_or_global_mut();
                        file.map(|file| file.drafts.restore_source(&saved))
                            .is_some()
                    },
                ))
            },
        );
    }
}
