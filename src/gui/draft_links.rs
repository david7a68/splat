//! GPUI controls for the registry's actions. Menu choices resolve names only when open.
#![deny(
    clippy::wildcard_enum_match_arm,
    clippy::match_wildcard_for_single_variants
)]

#[path = "library_drafts.rs"]
mod library_drafts;
use super::{SplatRoot, pages};
use crate::gui::{kit, rail::rail_status, theme};
use crate::{Page, Splat, design::icons, unsaved::*};
use gpui::{Context, Div, IntoElement, ParentElement, Styled, Window};
use kit::v_flex;
use theme::RAIL_ITEM_GAP;

/// The rail resolves names only while its menu is open. Quit uses the same
/// destinations when a local write fails, including page-owned editors.
pub(super) fn saved_drafts(
    root: &mut SplatRoot,
    status: kit::Status,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> gpui::AnyElement {
    const MENU: &str = "rail-saved-drafts";
    let mut menu = kit::StatusMenu::new(MENU, status).hint("Resume a local draft");
    if kit::menu::is_open(&MENU.into(), window, cx) {
        let mut entries = switch_drafts(root, cx);
        if root.has_discarded_drafts() {
            entries.push(
                kit::MenuItem::new("Discarded drafts")
                    .on_click(kit::clicked(cx, SplatRoot::show_discarded_drafts)),
            );
        }
        if root.app.party.unconfirmed() {
            entries.push(
                kit::MenuItem::new("Review sheet changes")
                    .on_click(kit::clicked(cx, pages::party::review_changes)),
            );
        }
        if entries.is_empty() {
            entries.push(
                kit::MenuItem::new("Open the original editor to restore its draft")
                    .blocked(Some("The editor is not open.")),
            );
        }
        for entry in entries {
            menu = menu.item(entry);
        }
    }
    kit::layer::in_window(menu).into_any_element()
}

impl Splat {
    pub(super) fn local_drafts(
        &mut self,
        pages: &pages::States,
        failed_only: bool,
    ) -> Vec<(String, CloseWork)> {
        use super::links::Host;
        use splat_content::recovery::key;
        let mut rows = Vec::new();
        let open = |key: &str| {
            self.recovery.files().any(|file| {
                (!failed_only || file.failure().is_some() && file.drafts.changed())
                    && file.drafts.is_open(key)
            })
        };
        if !failed_only && open(key::CAMPAIGN_ADD) {
            rows.push((
                "New campaign · Settings".to_owned(),
                crate::unsaved::add_campaign(),
            ));
        }
        rows.extend(self.import_draft_rows(failed_only));
        if open(key::LIBRARY_FORMS) && failed_only {
            rows.extend(self.library_forms());
        }
        if !failed_only && self.processing.settings_draft() {
            rows.push((
                "Recording settings".to_owned(),
                crate::unsaved::recording_settings(),
            ));
        }
        rows.extend(self.library_draft_rows(failed_only));
        let Some(campaign) = self.campaigns.active_id() else {
            return rows;
        };
        if failed_only
            && !self
                .recovery
                .campaign
                .as_ref()
                .is_some_and(|f| f.failure().is_some() && f.drafts.changed())
        {
            return rows;
        }
        if let Some(run) = self.encounters.run() {
            let owner = run.id();
            for (label, field, review) in run.draft_locations() {
                rows.push((
                    format!("Fight · {label}"),
                    CloseWork::local("Run", "run/", format!("{owner}-{field}"), move |root| {
                        let app = &mut root.app;
                        if let Some(run) = app.encounters.run_mut().filter(|run| run.id() == owner)
                        {
                            review(run);
                            app.page = Page::Run;
                            app.lookup.open = false;
                            app.sessions.notes_open = false;
                        }
                    }),
                ));
            }
        }
        if self.world_page.answer().is_some() {
            rows.push((
                "Unfinished answers".into(),
                CloseWork::local("World", "world-answer", campaign.to_string(), move |root| {
                    let app = &mut root.app;
                    if app.campaigns.active_id() == Some(campaign)
                        && app.world_page.answer().is_some()
                    {
                        app.lookup.close();
                        app.sessions.notes_open = false;
                        app.world_page
                            .press_check_row(crate::world::page::View::Questions);
                        app.page = Page::World;
                    }
                }),
            ));
        }
        for id in self.timeline.length.journeys() {
            let at = self.timeline.position(id);
            let label = at.map_or_else(
                || format!("Timeline · How long · Missing journey {id}"),
                |at| format!("Timeline · How long · {}", self.timeline.events()[at].title),
            );
            let id = id.to_owned();
            let title = label.clone();
            rows.push((
                if at.is_none() {
                    format!("Review {label}")
                } else {
                    label
                },
                CloseWork::local("Timeline", key::JOURNEY_LENGTHS, id.clone(), move |root| {
                    let app = &mut root.app;
                    if app.campaigns.active_id() != Some(campaign) {
                        return;
                    }
                    if at.is_none() {
                        root.review_length(&id, title.clone());
                    } else if app.timeline.position(&id).is_some() {
                        app.page = Page::Timeline;
                        app.timeline_page.reveal(&id, &app.timeline);
                    }
                }),
            ));
        }
        if open(key::TRACKER_CHOICES) {
            rows.push((
                "Trackers · Changes left unchecked".into(),
                CloseWork::local("Trackers", key::TRACKER_CHOICES, String::new(), |root| {
                    pages::trackers::show(root, None);
                }),
            ));
        }
        rows.extend(pages.screen.draft_fields(campaign, &self.screen));
        let index = self.lookup.index();
        let entry_name = |id| {
            index.as_ref().and_then(|index| {
                index
                    .position(id)
                    .map(|at| index.items[at].entry.name.clone())
            })
        };
        let session_name = |app: &mut Splat, id| {
            app.sessions
                .gv_note_of(id)
                .map_or_else(|| "Unavailable session".to_owned(), |note| note.label())
        };
        for (entry, session) in pages.world.thread_drafts(campaign) {
            let subject = entry_name(entry);
            let missing = subject.is_none();
            let name = subject.unwrap_or_else(|| format!("Missing World note {entry}"));
            let label = format!("Thread · {name} · {}", session_name(self, session));
            rows.push((
                if missing {
                    format!("Review {label}")
                } else {
                    label.clone()
                },
                CloseWork::local(
                    "World",
                    key::WORLD_THREADS,
                    format!("{entry}-{session}"),
                    move |root| {
                        if root.app.campaigns.active_id() != Some(campaign) {
                            return;
                        }
                        if !root
                            .pages
                            .world
                            .thread_drafts(campaign)
                            .any(|pair| pair == (entry, session))
                            || missing
                                == root
                                    .app
                                    .lookup
                                    .index()
                                    .is_some_and(|index| index.position(entry).is_some())
                        {
                            return;
                        }
                        if missing {
                            pages::world::State::review_thread(
                                root,
                                (campaign, entry, session),
                                label.clone(),
                            );
                            return;
                        }
                        root.app.page = Page::World;
                        root.app.world_page.press_note(entry);
                        root.pages.world.focus_thread(campaign, entry, session);
                    },
                ),
            ));
        }
        for held in pages.editor_drafts.held(campaign) {
            let host = held.host;
            let draft = held.label;
            let key = if held.name.is_some() {
                key::ENTRY_NAMES
            } else {
                key::SLASH_NPCS
            };
            let (place, name) = match &host {
                Host::Session(id) => (
                    "Session",
                    id.map(|id| session_name(self, id)).unwrap_or_default(),
                ),
                Host::Template(path) => (
                    "Templates",
                    path.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
                Host::World(id) => ("World", entry_name(*id).unwrap_or_default()),
                Host::Encounter(id) => (
                    "Encounters",
                    self.encounters
                        .encounter_name(*id)
                        .or_else(|| self.encounters.group_name(*id))
                        .unwrap_or_default()
                        .to_owned(),
                ),
                Host::Event(id) => (
                    "Timeline",
                    self.timeline
                        .position(id)
                        .map(|at| self.timeline.events()[at].title.clone())
                        .unwrap_or_default(),
                ),
            };
            let label = if name.is_empty() {
                format!("{draft} · {place}")
            } else if matches!(host, Host::Session(_)) {
                format!("{draft} · {name}")
            } else {
                format!("{draft} · {place} · {name}")
            };
            let missing = held.name.is_none() && !host.available(self);
            rows.push((
                if missing {
                    format!("Review {label}")
                } else {
                    label.clone()
                },
                CloseWork::local(
                    place,
                    key,
                    format!("{host:?}-{:?}", held.name),
                    move |root| {
                        if root.app.campaigns.active_id() != Some(campaign) {
                            return;
                        }
                        if missing {
                            root.review_npc(campaign, host.clone(), label.clone());
                            return;
                        }
                        let app = &mut root.app;
                        if let Some((kind, task)) = &held.name {
                            root.pages.editor_drafts.request_name(
                                campaign,
                                (host.clone(), kind.clone(), task.clone()),
                                label.clone(),
                            );
                            app.lookup.close();
                            app.sessions.notes_open = false;
                        }
                        app.page = match &host {
                            Host::Session(id) => {
                                if let Some(id) = id {
                                    app.sessions.open(*id);
                                }
                                Page::Sessions
                            }
                            Host::World(id) => {
                                app.world_page.press_note(*id);
                                Page::World
                            }
                            Host::Template(_) => {
                                app.sessions
                                    .keep_editing(crate::sessions::page::CloseWork::Template);
                                app.sessions.gv_choose_template(&name);
                                Page::Sessions
                            }
                            Host::Event(id) => {
                                app.timeline_page.reveal(id, &app.timeline);
                                Page::Timeline
                            }
                            Host::Encounter(id) => {
                                if let Some(active) = app.campaigns.active_campaign() {
                                    if app.encounters.group_name(*id).is_some() {
                                        app.encounters.return_to_group(*id, &active);
                                    } else {
                                        let _ = app.encounters.edit_from_plan(*id, None, &active);
                                    }
                                }
                                Page::Encounters
                            }
                        };
                    },
                ),
            ));
        }
        rows
    }
}

impl SplatRoot {
    fn review_length(&mut self, id: &str, label: String) {
        if self.app.timeline.position(id).is_some() {
            return;
        }
        let Some(draft) = self.app.timeline.length.draft(id).cloned() else {
            return;
        };
        let id = id.to_owned();
        self.review_draft(
            format!("length:{id}"),
            label,
            "Restore this journey to edit its length.".into(),
            draft.0.clone(),
            move |root| {
                let book = &mut root.app.timeline;
                if book.position(&id).is_some() || !book.length.discard(&id, &draft) {
                    return None;
                }
                let owner = id.clone();
                let target = id.clone();
                let draft = draft.clone();
                Some(super::DiscardedDraft::new(
                    move |root| !root.app.timeline.length.pending(&owner),
                    move |root| {
                        root.app
                            .timeline
                            .length
                            .restore(target.clone(), draft.clone())
                    },
                ))
            },
        );
    }
}

/// A locked switcher lists the same owners as the rail. Only an open menu enumerates drafts.
pub(in crate::gui) fn switch_drafts(
    root: &mut SplatRoot,
    cx: &Context<SplatRoot>,
) -> Vec<kit::MenuItem> {
    use RailAction::Resume;
    let app = &root.app;
    let mut entries = Vec::new();
    if app.encounters.has_run() {
        entries.push(
            kit::MenuItem::new(crate::encounters::BACK_TO_FIGHT)
                .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Run, cx))),
        );
    }
    let resume_item = |label: String, action: RailAction| {
        kit::MenuItem::new(format!("Resume {label}")).on_click(cx.listener(
            move |root, _, _, cx| {
                follow_status(root, action.clone(), cx);
                cx.notify();
            },
        ))
    };
    let campaign = app.campaigns.active_id();
    for (owner, label) in app.sessions.form_drafts() {
        let work = session(crate::sessions::page::CloseWork::Form(owner));
        entries.push(
            kit::MenuItem::keyed(
                format!("session-form-{campaign:?}-{owner:?}"),
                format!("Resume {label}"),
            )
            .on_click(kit::clicked(cx, move |root| {
                if root.app.campaigns.active_id() == campaign {
                    crate::unsaved::resume(root, &work);
                }
            })),
        );
    }
    for (state, action) in app.statuses() {
        let Some(action) = action.filter(|_| state.icon == icons::DRAFT) else {
            continue;
        };
        if matches!(action, RailAction::Readers(_) | RailAction::Sheet) {
            continue;
        }
        let label = match action.link() {
            Link::SessionForm(_) => continue,
            Link::Settings(crate::SettingsForm::Recording) => continue,
            Link::CampaignRepair => {
                entries.extend(
                    app.campaign_content
                        .dirty_repairs()
                        .map(|path| campaign_repair_item(path, cx)),
                );
                continue;
            }
            Link::WorldRepair => {
                entries.extend(
                    app.world_page
                        .dirty_repairs()
                        .map(|path| repair_item(path, cx)),
                );
                continue;
            }
            Link::WorldNpc => {
                format!("{} · World", app.world_page.held_npc().unwrap_or_default())
            }
            Link::LookupNpc => format!(
                "{} · Lookup",
                app.lookup.generated_name().unwrap_or_default()
            ),
            Link::Plain | Link::Page(_) | Link::Settings(_) => state.word.to_owned(),
        };
        entries.push(resume_item(label, action));
    }
    for edit in app.world_edits() {
        entries.push(world_item(edit, cx));
    }
    for (label, work) in app.switch_files() {
        entries.push(resume_item(label, Resume(work)));
    }
    let owner = app.campaigns.active_id();
    for (label, work) in root.app.local_drafts(&root.pages, false) {
        let item = match work.local_choice() {
            Some((id, reason)) => {
                let item = kit::MenuItem::keyed(
                    format!("local-{owner:?}-{}-{id}", label.starts_with("Review ")),
                    label,
                );
                if let Some(reason) = reason {
                    item.detail(reason.to_owned())
                } else {
                    item
                }
            }
            None => kit::MenuItem::new(label),
        };
        entries.push(item.on_click(kit::clicked(cx, move |root| {
            if root.app.campaigns.active_id() == owner {
                resume(root, &work);
            }
        })));
    }
    entries
}

fn campaign_repair_item(path: &str, cx: &Context<SplatRoot>) -> kit::MenuItem {
    let path = path.to_owned();
    kit::MenuItem::keyed(format!("campaign-repair-{path}"), path.clone())
        .on_click(kit::clicked(cx, move |root| {
            resume_campaign_repair(root, &path)
        }))
}

fn repair_item(path: &str, cx: &Context<SplatRoot>) -> kit::MenuItem {
    let path = path.to_owned();
    kit::MenuItem::keyed(format!("repair-{path}"), path.clone())
        .on_click(kit::clicked(cx, move |root| resume_repair(root, &path)))
}

/// Open a lone draft directly. Name the reader when there is a choice.
fn world_drafts(
    root: &SplatRoot,
    state: &crate::design::Status<'static>,
    work: Option<CloseWork>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    const MENU: &str = "rail-world-drafts";
    let status = kit::Status::of(state);
    if let Some(work) = work {
        let place = work.place()?;
        return Some(
            kit::status_link("rail-world", status)
                .hint(format!("Resume editing the note in {place}."))
                .on_click(kit::clicked(cx, move |root| resume(root, &work)))
                .into_any_element(),
        );
    }
    let mut menu = kit::StatusMenu::new(MENU, status).hint("Choose a World note to keep editing.");
    if kit::menu::is_open(&MENU.into(), window, cx) {
        for edit in root.app.world_edits() {
            menu = menu.item(world_item(edit, cx));
        }
    }
    Some(kit::layer::in_window(menu).into_any_element())
}

fn world_item(edit: Edit, cx: &Context<SplatRoot>) -> kit::MenuItem {
    let Edit {
        reader,
        name,
        id,
        owner,
    } = edit;
    kit::MenuItem::keyed(format!("{reader}-{id}"), format!("{name} · {reader}"))
        .on_click(kit::clicked(cx, move |root| resume(root, &owner)))
}

pub(in crate::gui) fn follow_status(
    root: &mut SplatRoot,
    action: RailAction,
    cx: &mut Context<SplatRoot>,
) {
    use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};
    let app = &mut root.app;
    match action {
        Resume(work) | RailAction::Form(work) => resume(root, &work),
        RailAction::Sheet => pages::party::review_changes(root),
        RailAction::Readers(_) => {}
        Encounter if app.encounters.group_open_in_plan() => {
            app.page = Page::Sessions;
            app.sessions.show_group_plan();
        }
        Encounter | RailAction::Creature => app.page = Page::Encounters,
        SyncConflict(_) | SyncStopped if app.party.unconfirmed() => {
            pages::party::review_changes(root)
        }
        SyncStopped => {
            app.party.wants_combat_sync = true;
            app.page = Page::Party;
        }
        SyncConflict(owner) => {
            if app.party.can_open(owner) {
                pages::party::open_member(root, owner.character.to_string(), cx);
                root.app.party.wants_combat_sync = root.app.party.by_hand.form.is_none();
            } else {
                root.show_page(Page::Party, cx);
            }
        }
    }
}

pub(in crate::gui) fn draft_links(
    root: &mut SplatRoot,
    mut slot: Div,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (Div, Div) {
    let mut waiting = v_flex().gap(RAIL_ITEM_GAP);
    let mut index = 0usize;
    for (state, action) in root.app.statuses() {
        match &action {
            Some(RailAction::Form(owner)) => {
                let owner = owner.clone();
                waiting = waiting.child(
                    kit::status_link(state.word, kit::Status::of(&state))
                        .hint(format!("Resume editing. {}", state.word))
                        .on_click(kit::clicked(cx, move |root| resume(root, &owner))),
                );
                continue;
            }
            Some(RailAction::Sheet) => {
                waiting = waiting.child(
                    kit::status_link("rail-sheet-changes", kit::Status::of(&state))
                        .hint("Review unsent sheet changes in Party")
                        .on_click(kit::clicked(cx, pages::party::review_changes)),
                );
                continue;
            }
            Some(RailAction::Readers(work)) => {
                waiting = waiting.children(world_drafts(root, &state, work.clone(), window, cx));
                continue;
            }
            Some(
                RailAction::Resume(_)
                | RailAction::Creature
                | RailAction::Encounter
                | RailAction::SyncConflict(_)
                | RailAction::SyncStopped,
            )
            | None => {}
        }
        let id = ("rail-status", index);
        index += 1;
        if let Some(RailAction::Resume(owner)) = &action {
            match owner.link {
                Link::CampaignRepair => {
                    let mut repairs = root.app.campaign_content.dirty_repairs();
                    let Some(path) = repairs.next() else { continue };
                    let id = "rail-campaign-repairs";
                    if repairs.next().is_some() {
                        let mut menu = kit::StatusMenu::new(id, kit::Status::of(&state))
                            .hint("Choose a campaign note to keep repairing.");
                        if kit::menu::is_open(&id.into(), window, cx) {
                            for path in root.app.campaign_content.dirty_repairs() {
                                menu = menu.item(campaign_repair_item(path, cx));
                            }
                        }
                        waiting = waiting.child(kit::layer::in_window(menu));
                    } else {
                        let path = path.to_owned();
                        let file = std::path::Path::new(&path)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy();
                        let status = kit::Status::new(
                            icons::DRAFT,
                            format!("Repair draft · {file}"),
                            theme::color(state.color),
                        );
                        waiting = waiting.child(
                            kit::status_link(id, status)
                                .hint(format!("Resume repair of {path}"))
                                .on_click(kit::clicked(cx, move |root| {
                                    resume_campaign_repair(root, &path)
                                })),
                        );
                    }
                    continue;
                }
                Link::WorldRepair if root.app.world_page.dirty_repairs().nth(1).is_some() => {
                    let id = "rail-repairs";
                    let mut menu = kit::StatusMenu::new(id, kit::Status::of(&state))
                        .hint("Choose a World note to keep repairing.");
                    if kit::menu::is_open(&id.into(), window, cx) {
                        for path in root.app.world_page.dirty_repairs() {
                            menu = menu.item(repair_item(path, cx));
                        }
                    }
                    waiting = waiting.child(kit::layer::in_window(menu));
                    continue;
                }
                Link::WorldNpc | Link::LookupNpc
                    if let (Some(world), Some(lookup)) = (
                        root.app.world_page.held_npc(),
                        root.app.lookup.generated_name(),
                    ) =>
                {
                    if matches!(owner.link, Link::WorldNpc) {
                        let mut menu = kit::StatusMenu::new("rail-npcs", kit::Status::of(&state))
                            .hint("Choose a generated character to review.");
                        for (name, place, work) in [
                            (world, "World", world_npc()),
                            (lookup, "Lookup", lookup_npc()),
                        ] {
                            menu = menu.item(
                                kit::MenuItem::keyed(place, format!("{name} · {place}"))
                                    .on_click(kit::clicked(cx, move |root| resume(root, &work))),
                            );
                        }
                        waiting = waiting.child(kit::layer::in_window(menu));
                    }
                    continue;
                }
                Link::WorldRepair
                | Link::WorldNpc
                | Link::LookupNpc
                | Link::SessionForm(_)
                | Link::Page(_)
                | Link::Plain
                | Link::Settings(_) => {}
            }
        }
        let line = rail_status(root, id, state, action, None, cx);
        if state.icon == icons::DRAFT {
            waiting = waiting.child(line);
        } else {
            slot = slot.child(line);
        }
    }
    (slot, waiting)
}
pub(in crate::gui) fn file_links(root: &SplatRoot, mut slot: Div, cx: &Context<SplatRoot>) -> Div {
    for file in root.app.file_links() {
        let link = kit::status_link(file.id, kit::Status::of(&file.status)).hint(file.hint);
        slot = slot.child(match file.action {
            FileAction::Resume(work) => {
                link.on_click(kit::clicked(cx, move |root| resume(root, &work)))
            }
            FileAction::Open(page) => {
                link.on_click(cx.listener(move |root, _, _, cx| root.show_page(page, cx)))
            }
        });
    }
    slot
}
impl RailAction {
    fn link(&self) -> Link {
        match self {
            Self::Resume(work) | Self::Form(work) => work.link,
            Self::Sheet
            | Self::Readers(_)
            | Self::Encounter
            | Self::Creature
            | Self::SyncStopped
            | Self::SyncConflict(_) => Link::Plain,
        }
    }
    pub(in crate::gui) fn hint(&self, app: &Splat, word: &str) -> Option<String> {
        let page = |page: Page| Some(format!("{word}. Open {} to review it.", page.name()));
        match self {
            Self::SyncStopped => Some(splat_party::party::SyncStopped::hover().to_owned()),
            Self::SyncConflict(_) => Some("Review conflicting sheet changes in Party.".to_owned()),
            Self::Resume(_)
            | Self::Form(_)
            | Self::Sheet
            | Self::Readers(_)
            | Self::Encounter
            | Self::Creature => match self.link() {
                Link::WorldNpc => app
                    .world_page
                    .held_npc()
                    .map(|name| format!("{word}: {name}. Show its card on World.")),
                Link::LookupNpc => app
                    .lookup
                    .generated_name()
                    .map(|name| format!("{word}: {name}. Show it in Lookup.")),
                Link::Page(target) => page(target),
                Link::CampaignRepair => page(Page::Campaign),
                Link::WorldRepair => page(Page::World),
                Link::Settings(form) if app.recovery.sole_saved_form() == Some(form) => {
                    Some(format!("{word} saved locally. Return to your edits."))
                }
                Link::Plain | Link::SessionForm(_) | Link::Settings(_) => {
                    Some(format!("{word}. Return to your edits."))
                }
            },
        }
    }
}
