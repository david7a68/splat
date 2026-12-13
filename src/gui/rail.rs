//! The rail keeps one place per section. Encounters owns the list, builder and fight.
//! The status slot grows up from the bottom group so its controls stay in place.
use super::{SplatRoot, icons, kit, theme};
use crate::gui::kit::{WithTooltip as _, h_flex, v_flex};
use crate::gui::theme::TypeFace;
use crate::{CloseWork, Page, RailAction, SettingsTab, settings::Account};
use gpui::{Context, Div, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use theme::{RAIL_ITEM_GAP, S, Type, XS, colors};

/// The campaign switcher's slot: two `Small` lines of a long name and its frame.
const SELECTOR_HEIGHT: f32 = 44.0;

/// The rail's column (`Splat::rail`, `Column::left("navigation", …)`): wider in a wide window,
/// except at the table (the run page); the DM can drag it wider, up to `RAIL_DRAG_MAX_WIDTH`,
/// but not at the table, where the roster needs the room.
pub fn column(root: &SplatRoot, window: &Window) -> kit::EdgeColumn {
    let at_table = root.app.visible_page() == Some(Page::Run);
    let natural = if !at_table && window.viewport_size().width >= theme::RAIL_WIDE_FROM {
        theme::RAIL_WIDE_WIDTH
    } else {
        theme::RAIL_WIDTH
    };
    let widest = if at_table {
        natural
    } else {
        theme::RAIL_DRAG_MAX_WIDTH
    };
    kit::EdgeColumn::new(
        kit::edge::NAVIGATION,
        kit::edge::Side::Left,
        natural,
        theme::RAIL_WIDTH..=widest,
    )
    .page_keeps(theme::RAIL_LEAVES_WINDOW)
}

/// The rail's width now: its natural width, or the one the DM dragged it to.
pub fn width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> gpui::Pixels {
    column(root, window).width(window.viewport_size().width, cx)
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
        .child(switcher(root, cx))
        .children(root.app.campaigns.switch_error().map(|reason| {
            let status = kit::Status::new(icons::ERROR, "Switch failed", c.result.error);
            kit::status_link("rail-switch-error", status)
                .hint(format!("{reason} Open Settings to review the campaigns."))
                .show_hint_on_focus()
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.settings_tab = SettingsTab::Account;
                    root.show_page(Page::Settings, cx);
                }))
        }))
        .child(kit::gap(S))
        .child(
            kit::NavItem::new("nav-screen", icons::SCREEN, Page::Screen.name())
                .selected(page == Some(Page::Screen))
                .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Screen, cx))),
        );
    let review = root.app.campaign_content.review_detail();
    for (item, icon) in [
        (Page::Encounters, icons::ENCOUNTERS),
        (Page::Sessions, icons::SESSIONS),
        (Page::Timeline, icons::TIMELINE),
        (Page::World, icons::WORLD),
        (Page::Party, icons::PARTY),
        (Page::Library, icons::LIBRARY),
        (Page::Campaign, icons::CAMPAIGN),
    ] {
        let detail = match item {
            Page::Campaign => review.clone(),
            _ => None,
        };
        top = top.child(
            kit::NavItem::new(
                gpui::ElementId::Name(format!("nav-{}", item.name()).into()),
                icon,
                item.name(),
            )
            .detail(detail)
            .selected(page == Some(item))
            .on_click(cx.listener(move |root, _, _, cx| root.show_page(item, cx))),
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
        .child(top)
        .child(div().flex_1().min_h_0())
        .child(slot)
        .child(lower)
}

/// The campaign switcher (`Campaigns::selector`): the active campaign's name, a lock while the
/// campaign cannot change. Its menu lists the campaigns, one line each, then after a rule
/// `No campaign` and `Add campaign` (its last item).
fn switcher(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Div {
    let campaigns = &root.app.campaigns;
    let blocked = root.app.blocked_switch();
    let lock = campaigns.switcher_lock(blocked).map(str::to_owned);
    let all = campaigns.all();
    let active = campaigns.active_id();
    let options: Vec<_> = campaigns
        .labeled_campaigns()
        .map(|(campaign, label)| (Some(campaign.id), label))
        .chain((!all.is_empty()).then(|| (None, "No campaign".to_owned())))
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
        .child(dropdown.density(theme::Density::Read))
}

/// The status slot above Lookup: a recording, the rail's statuses, the trackers' sign, and words
/// that could not be saved, each leading to where the DM can act.
fn status_slot(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> Div {
    let app = &root.app;
    let mut slot = v_flex().gap(RAIL_ITEM_GAP);
    if app.party.reader.connection == splat_party::party_sync::live_rolls::Connection::Interrupted {
        slot = slot.child(
            kit::status_link(
                "rail-rolls-offline",
                kit::Status::new(icons::WARN, "Rolls offline", colors().result.error),
            )
            .hint("Lost the D&D Beyond connection. Show recent rolls (Alt+R)")
            .on_click(
                cx.listener(|root, _, window, cx| super::live_rolls::toggle(root, window, cx)),
            ),
        );
    }
    if let Some((_, roll)) = &app.number_preview {
        let detail = roll.detail.clone();
        let status = kit::Status::new(icons::DICE, roll.total.clone(), colors().accent);
        let link = kit::status_link("rail-preview", status).hint(detail.clone());
        slot = slot.child(
            v_flex()
                .min_w_0()
                .child(kit::secondary_text(format!("Preview · {}", roll.entry)).truncate())
                .child(kit::Popover::on_status(
                    "rail-roll-detail",
                    link,
                    move |_, _| {
                        kit::body_text(detail)
                            .max_w(theme::READER_MEASURE)
                            .p(S)
                            .into_any_element()
                    },
                )),
        );
    }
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
        slot = slot.child(
            kit::status_link("rail-recording", shown)
                .hint(full)
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.sessions.open_live_recording();
                    root.show_page(Page::Sessions, cx);
                })),
        );
    }
    if let Some(state) = app.recovery.status() {
        let status = kit::Status::of(&state);
        let reasons: Vec<_> = app.recovery.errors().map(str::to_owned).collect();
        if !reasons.is_empty() {
            let advice = app.recovery.advice();
            let link = kit::status_link("rail-draft-error", status)
                .hint(format!("{advice} {}", reasons.join(" ")))
                .show_hint_on_focus();
            slot = slot.child(kit::Popover::on_status(
                "rail-draft-help",
                link,
                move |_, _| {
                    v_flex()
                        .max_w(theme::READER_MEASURE)
                        .min_w_0()
                        .gap(S)
                        .p(S)
                        .child(kit::secondary_text(advice))
                        .children(reasons.into_iter().map(kit::body_text))
                        .into_any_element()
                },
            ));
        } else {
            slot = slot.child(kit::status(&status));
        }
    }
    for (owner, word, _) in app.pending_forms() {
        let status = kit::Status::new(icons::DRAFT, word, colors().document.unsaved);
        slot = slot.child(
            kit::status_link(word, status).on_click(kit::clicked(cx, move |root| {
                super::close::resume(root, owner);
            })),
        );
    }
    // On an offline restart there was no connection to lose, so no Sync stopped notice.
    if !app.party.connected() && !app.party.sync_stopped && app.party.unconfirmed() {
        let status = kit::Status::new(icons::DRAFT, "Sheet changes", colors().document.unsaved);
        slot = slot.child(
            kit::status_link("rail-sheet-changes", status)
                .hint("Review unconfirmed sheet changes in Party")
                .on_click(kit::clicked(cx, super::pages::party::review_changes)),
        );
    }
    if app.any_unsaved_edits() {
        slot = slot.child(world_drafts(root, window, cx));
    }
    for (index, (state, action)) in root.app.statuses().into_iter().enumerate() {
        slot = slot.child(rail_status(
            root,
            ("rail-status", index),
            state,
            action,
            None,
            cx,
        ));
    }
    if let Some(trackers) = trackers_status(root, cx) {
        slot = slot.child(trackers);
    }
    let app = &root.app;
    for (lost, word, target) in [
        (
            app.sessions.busy_with_edit(),
            if app.sessions.notes_changed_on_disk() {
                "Notes changed"
            } else {
                "Notes not saved"
            },
            Page::Sessions,
        ),
        (
            app.timeline.not_saved(),
            app.timeline.rail_word(),
            Page::Timeline,
        ),
    ] {
        if !lost {
            continue;
        }
        let attention = match target {
            Page::Sessions => app.sessions.attention_status(),
            _ => app.timeline.attention_status(),
        };
        let status = kit::Status::new(
            attention.map_or(icons::ERROR, |state| state.icon),
            word,
            attention.map_or(colors().document.invalid, |state| theme::color(state.color)),
        );
        let hint = match target {
            Page::Sessions if app.sessions.notes_changed_on_disk() => "Notes changed on disk",
            Page::Timeline => attention.map_or(word, |state| state.word),
            _ => word,
        };
        slot = slot.child(
            kit::status_link(
                gpui::ElementId::Name(format!("rail-lost-{}", target.name()).into()),
                status,
            )
            .hint(hint)
            .on_click(cx.listener(move |root, _, _, cx| root.show_page(target, cx))),
        );
    }
    slot
}

/// Open a lone draft directly. Name the reader when there is a choice.
fn world_drafts(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> Div {
    const MENU: &str = "rail-world-drafts";
    let status = kit::Status::new(icons::DRAFT, crate::WORLD_DRAFT, colors().document.unsaved);
    let link =
        kit::status_link("rail-world", status).on_click(cx.listener(|root, _, window, cx| {
            match root.app.world_edits().as_slice() {
                [] => return,
                [(_, owner)] => super::close::resume(root, *owner),
                _ => kit::menu::open_popup(MENU, window, cx),
            }
            cx.notify();
        }));
    let id = gpui::ElementId::from(MENU);
    let column = v_flex().child(link);
    if !kit::menu::is_open(&id, window, cx) {
        return column;
    }
    let mut menu = kit::LayerMenu::new(id);
    for (name, owner) in root.app.world_edits() {
        let (reader, id) = match owner {
            CloseWork::World(id) => ("World", id),
            CloseWork::Lookup(id) => ("Lookup", id),
            _ => unreachable!("only note edits are listed"),
        };
        menu = menu.item(
            kit::MenuItem::keyed(format!("{reader}-{id}"), format!("{name} · {reader}")).on_click(
                kit::clicked(cx, move |root| super::close::resume(root, owner)),
            ),
        );
    }
    column.child(menu)
}

/// The trackers' sign (`Splat::trackers_status`): `Due N` while notices are due, or `Trackers not
/// read`; nothing with no house rule note in play.
fn trackers_status(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<impl IntoElement> {
    let trackers = &root.app.trackers;
    if !trackers.in_play() {
        return None;
    }
    let due = trackers.due();
    let not_read = if trackers.unreadable.is_some() {
        Some(crate::trackers::ledger::FILE)
    } else if trackers.rules.unreadable.is_some() {
        Some("A house rule file")
    } else {
        None
    };
    let (status, hint) = if let Some(file) = not_read {
        (
            kit::Status::new(icons::ERROR, "Trackers not read", colors().result.error),
            format!("{file} cannot be read. Open Trackers (Ctrl+T)."),
        )
    } else if due > 0 {
        (
            kit::Status::new(icons::BELL, format!("Due {due}"), colors().text),
            format!(
                "{} due. Open Trackers (Ctrl+T).",
                crate::design::count(due, "notice is", "notices are")
            ),
        )
    } else {
        return None;
    };
    Some(
        kit::status_link("rail-trackers", status)
            .hint(hint)
            .on_click(kit::clicked(cx, |root| {
                let first = root
                    .app
                    .trackers
                    .state
                    .due
                    .first()
                    .map(|row| row.id.clone());
                super::pages::trackers::show(root, first);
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
    use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};
    let word = state.word;
    let full = match (action, account) {
        (Some(Resume(CloseWork::WorldNpc)), _) => app.world_page.held_npc()
            .map(|name| format!("{word}: {name}. Show its card on World.")),
        (Some(Resume(CloseWork::LookupNpc)), _) => app.lookup.generated_name()
            .map(|name| format!("{word}: {name}. Show it in Lookup.")),
        (Some(SyncStopped), _) => Some(splat_party::party::SyncStopped::hover().to_owned()),
        (_, Some(Account::Failed)) if app.settings.signed_out() => Some("Signed out of D&D Beyond".to_owned()),
        (_, Some(Account::NotConnected)) => Some("Not connected to D&D Beyond. Splat works without it; connect in Settings to read a party.".to_owned()),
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
    let Some(action) = action else {
        let line = h_flex()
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
        .on_click(kit::clicked(cx, move |root| {
            let app = &mut root.app;
            match action {
                Resume(work) => super::close::resume(root, work),
                Encounter if app.encounters.group_open_in_plan() => {
                    app.page = Page::Sessions;
                    app.sessions.show_group_plan();
                }
                Encounter | RailAction::Creature => app.page = Page::Encounters,
                SyncConflict | SyncStopped if app.party.unconfirmed() => {
                    super::pages::party::review_changes(root)
                }
                SyncStopped => {
                    app.party.wants_combat_sync = true;
                    app.page = Page::Party;
                }
                SyncConflict => {}
            }
        }))
        .into_any_element()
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
    let wide = width(root, window, cx) >= theme::RAIL_WIDE_WIDTH;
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
            .on_click(cx.listener(move |root, _, window, cx| {
                // The rail names a view. Ctrl+K still focuses or closes the current panel.
                let lookup = &mut root.app.lookup;
                if lookup.place() != crate::lookup::Place::Arranged {
                    lookup.back_from_trackers();
                }
                if lookup.place() == crate::lookup::Place::Panel && trackers {
                    lookup.take_keyboard();
                    cx.notify();
                } else {
                    root.lookup_key(window, cx);
                }
            })),
        )
        .child(
            kit::NavToggle::new(
                "nav-trackers",
                icons::BELL,
                "Trackers",
                if wide { "Ctrl+T" } else { "" },
                trackers,
            )
            .hint("The house rules’ trackers, beside this page (Ctrl+T)")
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
            .hint("This session’s notes, beside this page (Ctrl+J)")
            .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx))),
        )
        .child(
            kit::h_flex()
                .child(
                    div().flex_1().min_w_0().child(
                        kit::NavItem::new("nav-settings", icons::SETTINGS, Page::Settings.name())
                            .selected(page == Some(Page::Settings))
                            .on_click(
                                cx.listener(|root, _, _, cx| root.show_page(Page::Settings, cx)),
                            ),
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
            .min_h(theme::Type::Small.line_px() * 2.0)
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
                                        super::live_rolls::toggle(root, window, cx)
                                    })),
                            )
                        },
                    ),
            ),
    );
    lower
}
