//! The rail keeps one place per section. Encounters owns the list, builder and fight.
//! The status list scrolls between the fixed page and panel controls.
use super::{SplatRoot, icons, kit, pages::settings::Reveal, theme};
use crate::gui::kit::{WithTooltip as _, h_flex, v_flex};
use crate::gui::theme::TypeFace;
use super::unsaved::{RailAction, CloseWork};
use crate::{Page, SettingsTab, settings::Account};
use gpui::{Context, Div, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use theme::{RAIL_ITEM_GAP, S, Type, XS, colors};

/// The campaign switcher's slot: two `Small` lines of a long name and its frame.
const SELECTOR_HEIGHT: f32 = 44.0;

/// All pages keep the same rail. The minimum page width already allows for the run roster.
pub fn column(window: &Window) -> kit::EdgeColumn {
    let natural = if window.viewport_size().width >= theme::RAIL_WIDE_FROM {
        theme::RAIL_WIDE_WIDTH
    } else {
        theme::RAIL_WIDTH
    };
    kit::EdgeColumn::new(
        kit::edge::NAVIGATION,
        kit::edge::Side::Left,
        natural,
        theme::RAIL_WIDTH..=theme::RAIL_DRAG_MAX_WIDTH,
    )
    .page_keeps(theme::RAIL_LEAVES_WINDOW)
}

/// The rail's width now: its natural width, or the one the DM dragged it to.
pub fn width(window: &Window, cx: &gpui::App) -> gpui::Pixels {
    column(window).width(window.viewport_size().width, cx)
}

/// A pointer press starts work on the page. Keyboard users can continue along the rail.
fn activate_page(
    root: &mut SplatRoot,
    page: Page,
    event: &gpui::ClickEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    root.show_page(page, cx);
    if !matches!(event, gpui::ClickEvent::Keyboard(_)) {
        window.focus(&root.focus, cx);
    }
}

/// Draw the rail.
pub fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<Div> {
    #[cfg(test)]
    if root.pages.reader.isolated {
        return div().id("rail").size_full();
    }
    let c = colors();
    let page = match root.app.visible_page() {
        Some(Page::Run) => Some(Page::Encounters),
        other => other,
    };
    let mut top = v_flex()
        .gap(RAIL_ITEM_GAP)
        .child(
            kit::h_flex()
                .justify_between()
                .gap(XS)
                .child(kit::text(Type::Title, c.text, "Splat"))
                .child(super::places::history(root, window, cx)),
        )
        .child(kit::gap(XS))
        .child(switcher(root, window, cx))
        .child(kit::gap(S))
        .child(
            kit::NavItem::new("nav-screen", icons::SCREEN, Page::Screen.name())
                .hint(super::keys::page_hint(Page::Screen))
                .selected(page == Some(Page::Screen))
                .on_click(cx.listener(|root, event, window, cx| {
                    activate_page(root, Page::Screen, event, window, cx)
                })),
        );
    for (item, icon) in [
        (Page::Encounters, icons::ENCOUNTERS),
        (Page::Sessions, icons::SESSIONS),
        (Page::Timeline, icons::TIMELINE),
        (Page::World, icons::WORLD),
        (Page::Party, icons::PARTY),
        (Page::Library, icons::LIBRARY),
        (Page::Campaign, icons::CAMPAIGN),
    ] {
        top = top.child(
            kit::NavItem::new(
                gpui::ElementId::Name(format!("nav-{}", item.name()).into()),
                icon,
                item.name(),
            )
            .hint(super::keys::page_hint(item))
            .selected(page == Some(item))
            .on_click(cx.listener(move |root, event, window, cx| {
                activate_page(root, item, event, window, cx)
            })),
        );
    }
    if let Some(review) = root.app.campaign_content.review_detail() {
        top = top.child(
            kit::h_flex().pl(S).child(
                kit::Link::new("rail-campaign-review", review)
                    .small()
                    .on_click(cx.listener(|root, event, window, cx| {
                        activate_page(root, Page::Campaign, event, window, cx);
                        root.app.set_campaign_tab(crate::CampaignTab::Packages);
                        root.pages.campaigns.review_start = 0;
                    })),
            ),
        );
    }
    let slot = status_slot(root, window, cx);
    let lower = lower_group(root, page, window, cx);
    div()
        .id("rail")
        .flex()
        .flex_col()
        .size_full()
        .p(S)
        .bg(c.rail)
        .border_r(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(top.flex_none())
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(kit::scroll_column("rail-statuses", slot)),
        )
        .child(lower.flex_none())
}

/// The campaign switcher (`Campaigns::selector`): the active campaign's name, a lock while the
/// campaign cannot change. Its menu lists the campaigns, one line each, then after a rule
/// `Close campaign` when a campaign is open and `Add campaign` (its last item).
fn switcher(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> Div {
    let campaigns = &root.app.campaigns;
    let blocked = root.app.blocked_switch();
    let lock = campaigns.switcher_lock(blocked).map(str::to_owned);
    let all = campaigns.all();
    let active = campaigns.active_id();
    let options: Vec<_> = campaigns
        .labeled_campaigns()
        .map(|(campaign, label)| (Some(campaign.id), label))
        .chain(active.map(|_| (None, "Close campaign".to_owned())))
        .collect();
    let label = options
        .iter()
        .find(|(id, _)| id.is_some() && *id == active)
        .map_or_else(
            || campaigns.switcher_label().to_owned(),
            |(_, label)| label.clone(),
        );
    let mut dropdown = kit::Dropdown::keyed(
        "active-campaign",
        format!("Active campaign: {label}"),
        options,
        active.map(Some),
    )
    .group_at(all.len())
    .one_line()
    .placeholder(label)
    .small()
    .blocked(lock)
    .lock_when_blocked()
    .on_select(
        cx.listener(move |root, chosen: &Option<uuid::Uuid>, _, cx| {
            let id = *chosen;
            if id != root.app.campaigns.active_id()
                && id.is_none_or(|id| {
                    root.app
                        .campaigns
                        .all()
                        .iter()
                        .any(|campaign| campaign.id == id)
                })
                && root
                    .app
                    .campaigns
                    .switcher_lock(root.app.blocked_switch())
                    .is_none()
                && root.can_leave_campaign()
            {
                root.app.campaigns.choose(id);
            }
            cx.notify();
        }),
    );
    if kit::menu::is_open(&"active-campaign".into(), window, cx) {
        dropdown = dropdown.compact_choices(
            (window.viewport_size().width * 0.55).min(theme::READER_MEASURE * 1.5),
            all.iter()
                .map(|campaign| format!("{}\n{}", campaign.name, campaign.path.display())),
        );
        if blocked.is_some() {
            dropdown = dropdown.remedies(switch_drafts(root, cx));
        }
    }
    // The last item, with or without campaigns: it opens the add form.
    dropdown = dropdown.command(kit::MenuItem::new("Add campaign").on_click(cx.listener(
        |root, _, _, cx| {
            root.app.campaigns.focus_add();
            root.app.settings_tab = SettingsTab::Account;
            root.show_page(Page::Settings, cx);
        },
    )));
    div()
        .h(px(SELECTOR_HEIGHT))
        .flex_none()
        .child(kit::layer::in_window(
            dropdown.density(theme::Density::Read),
        ))
}

/// A locked switcher lists the same owners as the rail. Only an open menu enumerates drafts.
fn switch_drafts(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<kit::MenuItem> {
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
    for (name, owner) in app.world_edits() {
        entries.push(world_item(name, owner, cx));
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
        entries.push(resume("Timeline".to_owned(), Resume(CloseWork::Timeline)));
    }
    entries
}

fn campaign_repair_item(path: &str, cx: &Context<SplatRoot>) -> kit::MenuItem {
    let path = path.to_owned();
    kit::MenuItem::keyed(format!("campaign-repair-{path}"), path.clone())
        .on_click(kit::clicked(cx, move |root| {
            super::unsaved::resume_campaign_repair(root, &path)
        }))
}

fn repair_item(path: &str, cx: &Context<SplatRoot>) -> kit::MenuItem {
    let path = path.to_owned();
    kit::MenuItem::keyed(format!("repair-{path}"), path.clone())
        .on_click(kit::clicked(cx, move |root| {
            super::unsaved::resume_repair(root, &path)
        }))
}

/// The status slot above Lookup: a recording, the rail's statuses, the trackers' sign, and words
/// that could not be saved, each leading to where the DM can act.
fn status_slot(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> Div {
    let app = &root.app;
    let mut slot = v_flex()
        .gap(RAIL_ITEM_GAP)
        .children(root.app.campaigns.switch_error().map(|reason| {
            let status = kit::Status::new(icons::ERROR, "Switch failed", colors().result.error);
            kit::status_link("rail-switch-error", status)
                .hint(format!("{reason} Open Settings to review the campaigns."))
                .show_hint_on_focus()
                .on_click(cx.listener(|root, event, window, cx| {
                    root.app.settings_tab = SettingsTab::Account;
                    root.pages.settings.reveal = Some(Reveal::CampaignResults);
                    activate_page(root, Page::Settings, event, window, cx);
                }))
        }));
    if app.party.reader.connection == splat_party::party_sync::live_rolls::Connection::Interrupted {
        slot = slot.child(
            kit::status_link(
                "rail-rolls-offline",
                kit::Status::new(icons::WARN, "Rolls offline", colors().result.error),
            )
            .hint("Lost the D&D Beyond connection. Show recent rolls (Alt+R)")
            .details(super::live_rolls::open(window, cx))
            .on_click(
                cx.listener(|root, _, window, cx| super::live_rolls::toggle_rail(root, window, cx)),
            ),
        );
    }
    let mut information = v_flex().gap(RAIL_ITEM_GAP);
    if let (Some(status), Some(words)) = (
        app.sessions.rail_recording_status(),
        app.sessions.recording_detail(),
    ) {
        let state = status.word;
        let full = if state == "Processed" && app.sessions.job_warned() {
            crate::sessions::page::processed_warning().word.to_owned()
        } else {
            app.sessions
                .recording_hover()
                .unwrap_or_else(|| state.to_owned())
        };
        let shown = kit::Status::new(status.icon, words, theme::color(status.word_color()))
            .icon_color(theme::color(status.icon_color()));
        let line = kit::status_link("rail-recording", shown)
            .hint(format!("{full} · Open the recording in Session."))
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.sessions.open_live_recording();
                root.show_page(Page::Sessions, cx);
            }));
        if app.sessions.job_warned() || state == "Failed" {
            slot = slot.child(line);
        } else {
            information = information.child(line);
        }
    }
    if let Some(state) = app.recovery.status() {
        let status = kit::Status::of(&state);
        let reasons: Vec<_> = app.recovery.errors().map(str::to_owned).collect();
        if !reasons.is_empty() {
            let advice = app.recovery.advice();
            let link = kit::status_link("rail-draft-error", status)
                .hint(format!("{advice} {}", reasons.join(" ")))
                .show_hint_on_focus();
            let details = super::recovery::fault_details(app, root.copied_draft.as_ref(), cx);
            slot = slot.child(kit::layer::in_window(kit::Popover::on_status(
                "rail-draft-help",
                link,
                move |_, _| details.w(theme::READER_MEASURE).p(S).into_any_element(),
            )));
        } else if !app
            .recovery
            .sole_saved_form()
            .is_some_and(|form| form.unsaved(app))
        {
            information = information.child(kit::status(&status).pl(XS));
        }
    }
    if matches!(root.state_retry, Some(super::StateRetry::Repeated(_))) {
        let link = kit::status_link(
            "rail-window-error",
            kit::Status::new(icons::WARN, "Window layout not saved", colors().muted),
        )
        .hint("Splat will try to save the window layout again automatically.");
        slot = slot.child(kit::layer::in_window(kit::Popover::on_status(
            "rail-window-help",
            link,
            |_, _| {
                kit::body_text("Splat will try to save the window layout again automatically.")
                    .max_w(theme::READER_MEASURE)
                    .p(S)
                    .into_any_element()
            },
        )));
    }
    let mut waiting = v_flex().gap(RAIL_ITEM_GAP);
    for (owner, word, _) in app.pending_forms() {
        let status = kit::Status::new(icons::DRAFT, word, colors().document.unsaved);
        waiting = waiting.child(
            kit::status_link(word, status)
                .hint(format!("Resume editing. {word}"))
                .on_click(kit::clicked(cx, move |root| {
                    super::unsaved::resume(root, owner);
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
                .on_click(kit::clicked(cx, super::pages::party::review_changes)),
        );
    }
    waiting = waiting.children(world_drafts(root, window, cx));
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
                                    super::unsaved::resume_campaign_repair(root, &path)
                                })),
                        );
                    }
                    continue;
                }
                CloseWork::WorldRepair if root.app.world_page.dirty_repairs().nth(1).is_some() => {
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
                                kit::MenuItem::keyed(place, format!("{name} · {place}")).on_click(
                                    kit::clicked(cx, move |root| super::unsaved::resume(root, work)),
                                ),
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
    if let Some(fault) = trackers_fault(root, cx) {
        slot = slot.child(fault);
    }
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
                super::unsaved::resume(root, CloseWork::Session(owner));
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
    if let Some(roll) = app.rail_roll(&root.ctx) {
        let detail = roll.detail;
        let status = kit::Status::new(icons::DICE, roll.total, colors().accent);
        let link = kit::status_link("rail-preview", status)
            .hint(format!("Show the roll for {}. {detail}", roll.entry));
        information = information.child(
            v_flex()
                .min_w_0()
                .child(kit::secondary_text(format!("Roll · {}", roll.entry)).pl(XS))
                .child(kit::layer::in_window(kit::Popover::on_status(
                    "rail-roll-detail",
                    link,
                    move |_, _| {
                        kit::body_text(detail)
                            .max_w(theme::READER_MEASURE)
                            .p(S)
                            .into_any_element()
                    },
                ))),
        );
    }
    slot.child(waiting).child(information)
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
    let status = kit::Status::new(icons::DRAFT, super::unsaved::WORLD_DRAFT, colors().document.unsaved);
    if !many {
        let place = work.place()?;
        return Some(
            kit::status_link("rail-world", status)
                .hint(format!("Resume editing the note in {place}."))
                .on_click(kit::clicked(cx, move |root| {
                    super::unsaved::resume(root, work)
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
        kit::clicked(cx, move |root| super::unsaved::resume(root, owner)),
    )
}

/// Read failures stay with the file faults. The Due count belongs to Trackers.
fn trackers_fault(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<impl IntoElement> {
    let trackers = &root.app.trackers;
    if !trackers.in_play() {
        return None;
    }
    let file = if trackers.unreadable.is_some() {
        crate::trackers::ledger::FILE
    } else if trackers.rules.unreadable.is_some() {
        "A house rule file"
    } else {
        return None;
    };
    let status = kit::Status::new(icons::ERROR, "Trackers not read", colors().result.error);
    Some(
        kit::status_link("rail-trackers", status)
            .hint(format!("{file} cannot be read. Open Trackers (Ctrl+T)."))
            .on_click(kit::clicked(cx, |root| {
                super::pages::trackers::show(root, None);
            })),
    )
}

/// One status line in the rail (`Splat::rail_status`). Some lead to where the DM can act on them;
/// the account line also says while the party is being read.
fn rail_status(
    root: &mut SplatRoot,
    id: impl Into<gpui::ElementId>,
    state: crate::design::Status<'static>,
    action: Option<RailAction>,
    account: Option<Account>,
    cx: &mut Context<SplatRoot>,
) -> gpui::AnyElement {
    let app = &root.app;
    use RailAction::{Resume, SyncConflict, SyncStopped};
    let word = state.word;
    let full = match (action, account) {
        (Some(Resume(CloseWork::WorldNpc)), _) => app.world_page.held_npc()
            .map(|name| format!("{word}: {name}. Show its card on World.")),
        (Some(Resume(CloseWork::LookupNpc)), _) => app.lookup.generated_name()
            .map(|name| format!("{word}: {name}. Show it in Lookup.")),
        (Some(SyncStopped), _) => Some(splat_party::party::SyncStopped::hover().to_owned()),
        (Some(SyncConflict(_)), _) => Some("Review conflicting sheet changes in Party.".to_owned()),
        (Some(Resume(work @ (CloseWork::CampaignRepair | CloseWork::WorldRepair | CloseWork::EncounterDraft | CloseWork::SessionFiles | CloseWork::Timeline))), _) => work.place().map(|place| format!("{word}. Open {place} to review it.")),
        (Some(Resume(CloseWork::Settings(form))), _) if app.recovery.sole_saved_form() == Some(form) =>
            Some(format!("{word} saved locally. Return to your edits.")),
        (Some(_), _) => Some(format!("{word}. Return to your edits.")),
        (_, Some(Account::Failed)) if app.settings.signed_out() => Some("Signed out of D&D Beyond".to_owned()),
        (_, Some(Account::NotConnected)) => Some("Not connected to D&D Beyond. Splat works without it. Connect in Settings to read a party.".to_owned()),
        (_, Some(Account::Connected)) => Some("Connected to D&D Beyond".to_owned()),
        _ => None,
    }.unwrap_or_else(|| word.to_owned());
    let updating = account.is_some() && app.party.connected() && app.party.busy();
    let full = if updating {
        format!("{full} · Updating the party")
    } else {
        full
    };
    if account == Some(Account::KeyringWarning) {
        // Two lines: the connection, then `Not remembered` under its word.
        let status = kit::Status::of(&crate::design::Status {
            word: "Connected",
            ..state
        });
        return v_flex()
            .id(id.into())
            .pl(XS)
            .role(gpui::Role::Label)
            .aria_label(word)
            .aria_description(full.clone())
            .with_tooltip(full)
            .min_h(theme::Type::Small.line_px() * 2.0)
            .child(kit::status(&status))
            .child(
                div()
                    .pl(theme::ICON_SLOT - XS)
                    .child(kit::secondary_text("Not remembered")),
            )
            .into_any_element();
    }
    let status = kit::Status::of(&state);
    if account == Some(Account::RemovalFailed) {
        return kit::status_link(id, status)
            .hint("Open Campaigns and account to try disconnecting again.")
            .on_click(cx.listener(|root, event, window, cx| {
                root.app.settings_tab = SettingsTab::Account;
                root.pages.settings.reveal = Some(Reveal::Connect);
                activate_page(root, Page::Settings, event, window, cx);
            }))
            .into_any_element();
    }
    if account == Some(Account::Failed) && !app.settings.signed_out() {
        return kit::status_link(id, status)
            .hint("Open Campaigns and account to see why the connection failed.")
            .on_click(cx.listener(|root, _, window, cx| root.open_account(window, cx)))
            .into_any_element();
    }
    let Some(action) = action else {
        let line = h_flex()
            .pl(XS)
            .gap(XS)
            .child(kit::status(&status))
            .when(updating, |line| {
                line.child(kit::icon(
                    icons::BUSY,
                    Type::Small,
                    colors().connection.busy,
                ))
            });
        return if account.is_some() {
            div()
                .id(id.into())
                .role(gpui::Role::Label)
                .aria_label(word)
                .aria_description(full.clone())
                .with_tooltip(full)
                .min_h(theme::Type::Small.line_px() * 2.0)
                .child(line)
                .into_any_element()
        } else {
            line.into_any_element()
        };
    };
    kit::status_link(id, status)
        .hint(full)
        .on_click(cx.listener(move |root, _, _, cx| {
            follow_status(root, action, cx);
            cx.notify();
        }))
        .into_any_element()
}

fn follow_status(root: &mut SplatRoot, action: RailAction, cx: &mut Context<SplatRoot>) {
    use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};
    let app = &mut root.app;
    match action {
        Resume(work) => super::unsaved::resume(root, work),
        Encounter if app.encounters.group_open_in_plan() => {
            app.page = Page::Sessions;
            app.sessions.show_group_plan();
        }
        Encounter | RailAction::Creature => app.page = Page::Encounters,
        SyncConflict(_) | SyncStopped if app.party.unconfirmed() => {
            super::pages::party::review_changes(root)
        }
        SyncStopped => {
            app.party.wants_combat_sync = true;
            app.page = Page::Party;
        }
        SyncConflict(owner) => {
            if app.party.can_open(owner) {
                super::pages::party::open_member(root, owner.character.to_string(), cx);
                root.app.party.wants_combat_sync = root.app.party.by_hand.form.is_none();
            } else {
                root.show_page(Page::Party, cx);
            }
        }
    }
}

/// Lookup, Trackers, Notes, Settings and the account line, at the rail's bottom edge.
fn lower_group(
    root: &mut SplatRoot,
    page: Option<Page>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let app = &root.app;
    let trackers = app.lookup.on_trackers();
    let due = app.trackers.due();
    let waiting = app.notes_gave_way && app.page != Page::Sessions;
    let mut lower = v_flex()
        .gap(RAIL_ITEM_GAP)
        .pt(XS)
        .child(
            kit::NavToggle::new(
                "nav-lookup",
                icons::SEARCH,
                "Lookup",
                "Ctrl+K",
                app.lookup.drawn() && !trackers,
            )
            .hint("Search everything, beside this page (Ctrl+K)")
            .on_click(cx.listener(|root, _, window, cx| root.lookup_key(window, cx))),
        )
        .child(
            kit::NavToggle::new("nav-trackers", icons::BELL, "Trackers", "Ctrl+T", trackers)
                .count((due > 0).then(|| {
                    let count = if due > 99 {
                        "99+".to_owned()
                    } else {
                        due.to_string()
                    };
                    kit::Button::quiet("nav-first-due", count)
                        .name("First due notice")
                        .density(theme::Density::Read)
                        .compact()
                        .reserve_label("0")
                        .hint(format!(
                            "{} due. Show the first notice.",
                            crate::design::count(due, "notice is", "notices are")
                        ))
                        .blocked(
                            (app.lookup.place() == crate::lookup::Place::Arranged)
                                .then_some("Finish arranging to open Trackers."),
                        )
                        .on_click(kit::clicked(cx, |root| {
                            if let Some(first) = root.app.trackers.state.due.first() {
                                let notice = first.id.clone();
                                super::pages::trackers::show(root, Some(notice));
                            }
                        }))
                }))
                .hint(if app.lookup.place() == crate::lookup::Place::Arranged {
                    "Finish arranging to open Trackers (Ctrl+T)"
                } else if trackers {
                    "Close Trackers (Ctrl+T)"
                } else {
                    "The house rules’ trackers, beside this page (Ctrl+T)"
                })
                .on_click(cx.listener(|root, _, window, cx| {
                    root.toggle_trackers(&super::ToggleTrackers, window, cx);
                })),
        )
        .child(
            kit::NavToggle::new(
                "nav-notes",
                icons::DRAFT,
                "Notes",
                "Ctrl+J",
                app.sessions.notes_open && app.page != Page::Sessions,
            )
            .waiting(waiting)
            .hint(if app.page == Page::Sessions {
                "Go to What happened (Ctrl+J)"
            } else if waiting {
                "Notes will return when you close Lookup. Go to Notes now (Ctrl+J)"
            } else {
                "Open or close this session’s notes beside the page (Ctrl+J)"
            })
            .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx))),
        )
        .child(
            kit::h_flex()
                .child(
                    div().flex_1().min_w_0().child(
                        kit::NavItem::new("nav-settings", icons::SETTINGS, Page::Settings.name())
                            .hint(Some("Open Settings (Ctrl+,)".to_owned()))
                            .selected(page == Some(Page::Settings))
                            .on_click(cx.listener(|root, event, window, cx| {
                                activate_page(root, Page::Settings, event, window, cx)
                            })),
                    ),
                )
                .child(
                    kit::IconButton::new("nav-keys", icons::KEYS, "Keys")
                        .hint("Keys of this page and of every page (F1)")
                        .toggled(super::keys::open(window, cx))
                        .on_click(cx.listener(|root, _, window, cx| {
                            super::keys::toggle(root, window, cx);
                        })),
                ),
        );
    // The account slot holds two `Small` lines, so a status that wraps never moves the others.
    let account = rail_status(
        root,
        "rail-account",
        root.app.settings.rail_status(),
        None,
        Some(root.app.settings.account()),
        cx,
    );
    lower = lower.child(
        div()
            .pt(XS)
            .h(theme::Type::Small.line_px() * 2.0 + XS)
            .child(
                kit::h_flex()
                    .child(div().flex_1().min_w_0().child(account))
                    .when(
                        root.app.party.reader.signed_in()
                            && root.app.settings.account() == Account::Connected,
                        |line| {
                            line.child(
                                kit::IconButton::new("nav-rolls", icons::DICE, "Recent rolls")
                                    .hint(super::live_rolls::hint(&root.app.party.reader))
                                    .on_click(cx.listener(|root, _, window, cx| {
                                        super::live_rolls::toggle_rail(root, window, cx)
                                    })),
                            )
                        },
                    ),
            ),
    );
    lower
}
