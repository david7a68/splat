//! The rail keeps one place per section. Encounters owns the list, builder and fight.
//! The status list scrolls between the fixed page and panel controls.
use super::draft_links::{self, follow_status, switch_drafts};
use super::{SplatRoot, icons, kit, pages::settings::Reveal, theme};
use crate::gui::kit::{WithTooltip as _, v_flex};
use crate::gui::theme::TypeFace;
use crate::unsaved::RailAction;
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
    let page = match root.app.page {
        Page::Run => Page::Encounters,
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
                .selected(page == Page::Screen)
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
            .selected(page == item)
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
    let (live, slot) = status_slot(root, window, cx);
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
        .child(top.children(live).flex_none())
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
    .when_some(campaigns.switch_error().and(active), |menu, id| {
        menu.trigger_label(Some(id), format!("Still open · {label}"))
    })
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
    dropdown = dropdown.command(
        kit::MenuItem::new("Add campaign")
            .on_click(cx.listener(|root, _, _, cx| root.add_campaign_in_settings(cx))),
    );
    div()
        .h(px(SELECTOR_HEIGHT))
        .flex_none()
        .child(kit::layer::in_window(
            dropdown.density(theme::Density::Read),
        ))
}

/// The status slot above Lookup: a recording, the rail's statuses, the trackers' sign, and words
/// that could not be saved, each leading to where the DM can act.
fn status_slot(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (Option<kit::status::StatusLink>, Div) {
    let mut live = None;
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
        let recording = app.sessions.recording_label();
        let hint = match recording {
            Some(session) => format!(
                "{session} · {full} · Ctrl+Shift+R to stop recording. Open the recording in Session."
            ),
            None => format!("{full} · Open the recording in Session."),
        };
        let line = kit::status_link("rail-recording", shown)
            .hint(hint)
            .show_hint_on_focus()
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.sessions.open_live_recording();
                root.show_page(Page::Sessions, cx);
            }));
        if recording.is_some() {
            live = Some(line);
        } else if app.sessions.job_warned() || state == "Failed" {
            slot = slot.child(line);
        } else {
            information = information.child(line);
        }
    }
    let mut menu = None;
    if let Some(state) = app.recovery.status() {
        let status = kit::Status::of(&state);
        let reasons: Vec<_> = app.recovery.errors().map(str::to_owned).collect();
        if !reasons.is_empty() {
            let advice = app.recovery.advice();
            let link = kit::status_link("rail-draft-error", status)
                .hint(format!("{advice} {}", reasons.join(" ")))
                .show_hint_on_focus();
            let mut details = super::recovery::fault_details(app, root.copied_draft.as_ref(), cx);
            if !app.recovery.at_risk.is_empty() || root.has_discarded_drafts() {
                menu = Some(kit::Status::new(
                    icons::DRAFT,
                    "Local drafts",
                    colors().muted,
                ));
                details = details.child(kit::button::line([kit::Button::secondary(
                    "fault-review-drafts",
                    "Review drafts",
                )
                .on_click(|_, window, cx| {
                    kit::menu::open_popup("rail-saved-drafts", window, cx);
                    window.refresh();
                })]));
            }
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
            if app.recovery.slow_write() {
                information = information.child(kit::status(&status).pl(XS));
            } else {
                menu = Some(status);
            }
        }
    }
    if let Some(status) = menu {
        information = information.child(draft_links::saved_drafts(root, status, window, cx));
    } else if root.has_discarded_drafts() {
        let status = kit::Status::new(icons::DRAFT, "Discarded drafts", colors().muted);
        information = information.child(
            kit::status_link("discarded-drafts", status)
                .hint("Review discarded drafts")
                .on_click(kit::clicked(cx, SplatRoot::show_discarded_drafts)),
        );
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
    let (mut slot, waiting) = draft_links::draft_links(root, slot, window, cx);
    if let Some(fault) = trackers_fault(root, cx) {
        slot = slot.child(fault);
    }
    let app = &root.app;
    let slot = draft_links::file_links(root, slot, cx);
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
    (live, slot.child(waiting).child(information))
}

/// Read failures stay with the file faults. The Due count belongs to Trackers.
fn trackers_fault(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<impl IntoElement> {
    let trackers = &root.app.trackers;
    if !trackers.in_play() {
        return None;
    }
    let (status, reason) = if trackers.unreadable.is_some() || trackers.rules.unreadable.is_some() {
        let file = if trackers.unreadable.is_some() {
            crate::trackers::ledger::FILE
        } else {
            "A house rule file"
        };
        (
            kit::Status::new(icons::ERROR, "Trackers not read", colors().result.error),
            format!("{file} cannot be read."),
        )
    } else if trackers.due_incomplete() {
        (
            kit::Status::new(icons::WARN, "Check rules", colors().result.warning),
            "Some notices may be missing.".to_owned(),
        )
    } else {
        return None;
    };
    Some(
        kit::status_link("rail-trackers", status)
            .hint(format!("{reason} Open Trackers (Ctrl+T)."))
            .on_click(kit::clicked(cx, |root| {
                super::pages::trackers::show(root, None);
            })),
    )
}

/// One status line in the rail (`Splat::rail_status`). Some lead to where the DM can act on them;
/// the account line also says while the party is being read.
pub(super) fn rail_status(
    root: &mut SplatRoot,
    id: impl Into<gpui::ElementId>,
    state: crate::design::Status<'static>,
    action: Option<RailAction>,
    account: Option<Account>,
    cx: &mut Context<SplatRoot>,
) -> gpui::AnyElement {
    let app = &root.app;

    let word = state.word;
    let full = match (&action, account) {
        (Some(action), _) => action.hint(app, word),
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
        let line = v_flex()
            .pl(XS)
            .child(kit::status(&status))
            .when(updating, |line| {
                line.child(kit::status(&kit::Status::new(
                    icons::BUSY,
                    "Updating",
                    colors().connection.busy,
                )))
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
            follow_status(root, action.clone(), cx);
            cx.notify();
        }))
        .into_any_element()
}

/// Lookup, Trackers, Notes, Settings and the account line, at the rail's bottom edge.
fn lower_group(
    root: &mut SplatRoot,
    page: Page,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let app = &mut root.app;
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
            .hint(if app.campaigns.active_id().is_none() {
                format!("{} (Ctrl+J)", super::keys::NOTES_SETUP)
            } else if app.page == Page::Sessions {
                app.sessions.notes_hint()
            } else if waiting {
                "Return to Notes (Ctrl+J)".to_owned()
            } else {
                "Open or close this session’s notes beside the page (Ctrl+J)".to_owned()
            })
            .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx))),
        )
        .child(
            kit::h_flex()
                .child(
                    div().flex_1().min_w_0().child(
                        kit::NavItem::new("nav-settings", icons::SETTINGS, Page::Settings.name())
                            .hint(Some("Open Settings (Ctrl+,)".to_owned()))
                            .selected(page == Page::Settings)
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
