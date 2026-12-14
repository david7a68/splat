//! GPUI controls for the registry's actions. Menu choices resolve names only when open.
use super::*;
use crate::gui::{kit, rail::rail_status, theme};
use gpui::{Context, Div, IntoElement, ParentElement, Styled, Window};
use kit::v_flex;
use theme::{RAIL_ITEM_GAP, colors};

/// A locked switcher lists the same owners as the rail. Only an open menu enumerates drafts.
pub(in crate::gui) fn switch_drafts(
    root: &SplatRoot,
    cx: &Context<SplatRoot>,
) -> Vec<kit::MenuItem> {
    use RailAction::Resume;
    let app = &root.app;
    let mut entries = Vec::new();
    let resume = |label: String, action: RailAction| {
        kit::MenuItem::new(format!("Resume {label}")).on_click(cx.listener(
            move |root, _, _, cx| {
                follow_status(root, action, cx);
                cx.notify();
            },
        ))
    };
    for (owner, word, _) in app.pending_forms() {
        entries.push(resume(word.to_owned(), Resume(owner)));
    }
    for (state, action) in app.statuses() {
        let Some(action) = action.filter(|_| state.icon == icons::DRAFT) else {
            continue;
        };
        let label = match action {
            Resume(CloseWork::Settings(crate::SettingsForm::Recording)) => continue,
            Resume(CloseWork::CampaignRepair) => {
                entries.extend(
                    app.campaign_content
                        .dirty_repairs()
                        .map(|path| campaign_repair_item(path, cx)),
                );
                continue;
            }
            Resume(CloseWork::WorldRepair) => {
                entries.extend(
                    app.world_page
                        .dirty_repairs()
                        .map(|path| repair_item(path, cx)),
                );
                continue;
            }
            Resume(CloseWork::WorldNpc) => {
                format!("{} · World", app.world_page.held_npc().unwrap_or_default())
            }
            Resume(CloseWork::LookupNpc) => format!(
                "{} · Lookup",
                app.lookup.generated_name().unwrap_or_default()
            ),
            _ => state.word.to_owned(),
        };
        entries.push(resume(label, action));
    }
    for (name,owner) in app.world_edits() {
        entries.push(world_item(name,owner,cx));
    }
    for (owner, draft) in app
        .sessions
        .edited_files()
        .filter(|(_, draft)| draft.unsaved())
    {
        let kind = if matches!(owner, crate::sessions::page::CloseWork::Template) {
            "Template"
        } else {
            "Notes"
        };
        let file = draft.path.file_stem().unwrap_or_default().to_string_lossy();
        entries.push(resume(
            format!("{kind} · {file}"),
            Resume(CloseWork::Session(owner)),
        ));
    }
    if app.timeline.unsaved() || app.timeline.not_saved() {
        entries.push(resume(
            "Timeline".to_owned(),
            Resume(CloseWork::Timeline),
        ));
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
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::AnyElement> {
    const MENU: &str = "rail-world-drafts";
    let mut first = None;
    let many = root.app.world_readers().into_iter().any(|(reader, owner)| {
        reader.any_edit_in_reader(|id, _| {
            let work = owner(id);
            *first.get_or_insert(work) != work
        })
    });
    let work = first?;
    let status = kit::Status::new(icons::DRAFT, WORLD_DRAFT, colors().document.unsaved);
    if !many {
        let place = work.place()?;
        return Some(
            kit::status_link("rail-world", status)
                .hint(format!("Resume editing the note in {place}."))
                .on_click(kit::clicked(cx, move |root| {
                    resume(root, work)
                }))
                .into_any_element(),
        );
    }
    let mut menu = kit::StatusMenu::new(MENU, status).hint("Choose a World note to keep editing.");
    if kit::menu::is_open(&MENU.into(), window, cx) {
        for (name, owner) in root.app.world_edits() {
            menu = menu.item(world_item(name, owner, cx));
        }
    }
    Some(kit::layer::in_window(menu).into_any_element())
}

fn world_item(name: String, owner: CloseWork, cx: &Context<SplatRoot>) -> kit::MenuItem {
    let (reader, id) = match owner {
        CloseWork::World(id) => ("World", id),
        CloseWork::Lookup(id) => ("Lookup", id),
        _ => unreachable!("only note edits are listed"),
    };
    kit::MenuItem::keyed(format!("{reader}-{id}"), format!("{name} · {reader}")).on_click(
        kit::clicked(cx, move |root| resume(root, owner)),
    )
}

pub(in crate::gui) fn follow_status(
    root: &mut SplatRoot,
    action: RailAction,
    cx: &mut Context<SplatRoot>,
) {
    use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};
    let app = &mut root.app;
    match action {
        Resume(work) => resume(root, work),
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
    let app = &root.app;
    let mut waiting = v_flex().gap(RAIL_ITEM_GAP);
    for (owner, word, _) in app.pending_forms() {
        let status = kit::Status::new(icons::DRAFT, word, colors().document.unsaved);
        waiting = waiting.child(
            kit::status_link(word, status)
                .hint(format!("Resume editing. {word}"))
                .on_click(kit::clicked(cx, move |root| {
                    resume(root, owner);
                })),
        );
    }
    // On an offline restart there was no connection to lose, so no Sync stopped notice.
    if !app.party.connected() && !app.party.sync_stopped && app.party.unconfirmed() {
        let status = kit::Status::new(
            icons::DRAFT,
            splat_party::combat_sync::UNSENT_SHEET_CHANGES,
            colors().document.unsaved,
        );
        waiting = waiting.child(
            kit::status_link("rail-sheet-changes", status)
                .hint("Review unsent sheet changes in Party")
                .on_click(kit::clicked(cx, pages::party::review_changes)),
        );
    }
    if app.any_unsaved_edits() {
        waiting = waiting.child(world_drafts(root, window, cx));
    }
    for (index, (state, action)) in root.app.statuses().into_iter().enumerate() {
        if let Some(RailAction::Resume(owner)) = action {
            match owner {
                CloseWork::CampaignRepair => {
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
                CloseWork::WorldRepair
                    if root.app.world_page.dirty_repairs().nth(1).is_some() =>
                {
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
                CloseWork::WorldNpc | CloseWork::LookupNpc
                    if let (Some(world), Some(lookup)) = (
                        root.app.world_page.held_npc(),
                        root.app.lookup.generated_name(),
                    ) =>
                {
                    if matches!(owner, CloseWork::WorldNpc) {
                        let mut menu = kit::StatusMenu::new("rail-npcs", kit::Status::of(&state))
                            .hint("Choose a generated character to review.");
                        for (name, place, work) in [
                            (world, "World", CloseWork::WorldNpc),
                            (lookup, "Lookup", CloseWork::LookupNpc),
                        ] {
                            menu = menu.item(
                                kit::MenuItem::keyed(place, format!("{name} · {place}"))
                                    .on_click(kit::clicked(cx, move |root| resume(root, work))),
                            );
                        }
                        waiting = waiting.child(kit::layer::in_window(menu));
                    }
                    continue;
                }
                _ => {}
            }
        }
        let line = rail_status(root, ("rail-status", index), state, action, None, cx);
        if state.icon == icons::DRAFT {
            waiting = waiting.child(line);
        } else {
            slot = slot.child(line);
        }
    }
    (slot, waiting)
}
pub(in crate::gui) fn file_links(root: &SplatRoot, mut slot: Div, cx: &Context<SplatRoot>) -> Div {
    let app = &root.app;
    for (owner, attention, word, hint) in app.sessions.attention_files() {
        let template = matches!(owner, crate::sessions::page::CloseWork::Template);
        let status = kit::Status::new(attention.icon, word, theme::color(attention.color));
        slot = slot.child(
            kit::status_link(
                if template {
                    "rail-lost-template"
                } else {
                    "rail-lost-Session"
                },
                status,
            )
            .hint(format!("{hint}. Open it in Session."))
            .on_click(kit::clicked(cx, move |root| {
                resume(root, CloseWork::Session(owner));
            })),
        );
    }
    if app.timeline.not_saved() {
        let attention = app.timeline.attention_status();
        let word = app.timeline.rail_word();
        let status = kit::Status::new(
            attention.map_or(icons::ERROR, |state| state.icon),
            word,
            attention.map_or(colors().document.invalid, |state| theme::color(state.color)),
        );
        slot = slot.child(
            kit::status_link("rail-lost-Timeline", status)
                .hint(format!(
                    "{}. Open Timeline to review the file.",
                    attention.map_or(word, |state| state.word)
                ))
                .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Timeline, cx))),
        );
    }
    slot
}
impl RailAction {
    pub(in crate::gui) fn hint(self, app: &Splat, word: &str) -> Option<String> {
        use RailAction::{Resume, SyncConflict, SyncStopped};
        match self {
            Resume(CloseWork::WorldNpc) => app
                .world_page
                .held_npc()
                .map(|name| format!("{word}: {name}. Show its card on World.")),
            Resume(CloseWork::LookupNpc) => app
                .lookup
                .generated_name()
                .map(|name| format!("{word}: {name}. Show it in Lookup.")),
            SyncStopped => Some(splat_party::party::SyncStopped::hover().to_owned()),
            SyncConflict(_) => Some("Review conflicting sheet changes in Party.".to_owned()),
            Resume(work @ (CloseWork::WorldRepair | CloseWork::CampaignRepair | CloseWork::EncounterDraft | CloseWork::SessionFiles | CloseWork::Timeline)) => work.place().map(|place| format!("{word}. Open {place} to review it.")),
            Resume(CloseWork::Settings(form)) if app.recovery.sole_saved_form() == Some(form) => {
                Some(format!("{word} saved locally. Return to your edits."))
            }
            _ => Some(format!("{word}. Return to your edits.")),
        }
    }
}
