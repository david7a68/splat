//! The rail: the campaign switcher, one place per page, the statuses, and the side panels.
use super::{SplatRoot, icons, keys, kit, live_rolls, pages, theme};
use crate::gui::kit::{
    Dropdown, IconButton, NavItem, NavToggle, Popover, Status, WithTooltip as _,
};
use crate::gui::kit::{clicked, layer, secondary_text, status_link, v_flex};
use crate::gui::theme::TypeFace;
use crate::{CampaignTab, Page, PageTab, SettingsTab, settings::Account, unsaved::Work};
use gpui::{AnyElement, ClickEvent, Context, Div, IntoElement, ParentElement, Pixels, Role};
use gpui::{Styled, Window, div, prelude::*, px};
use pages::settings::Reveal;
use splat_party::party_sync::live_rolls::Connection;
use theme::{RAIL_ITEM_GAP, S, Type, XS, colors};

const SELECTOR_HEIGHT: f32 = 44.0;

pub fn column(window: &Window) -> kit::EdgeColumn {
    let natural = match window.viewport_size().width >= theme::RAIL_WIDE_FROM {
        true => theme::RAIL_WIDE_WIDTH,
        false => theme::RAIL_WIDTH,
    };
    let range = theme::RAIL_WIDTH..=theme::RAIL_DRAG_MAX_WIDTH;
    kit::EdgeColumn::new(kit::edge::NAVIGATION, kit::edge::Side::Left, natural, range)
        .page_keeps(theme::RAIL_LEAVES_WINDOW)
}

pub fn width(window: &Window, cx: &gpui::App) -> Pixels {
    column(window).width(window.viewport_size().width, cx)
}

/// A pointer press starts work on the page. Keyboard users can continue along the rail.
fn go(
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot) -> Page + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, event, window, cx| {
        let page = act(root);
        root.show_page(page, cx);
        if !matches!(event, ClickEvent::Keyboard(_)) {
            window.focus(&root.focus, cx);
        }
    })
}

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
    let shown = match root.app.page {
        Page::Run => Page::Encounters,
        other => other,
    };
    let title = kit::h_flex()
        .justify_between()
        .gap(XS)
        .child(kit::text(Type::Title, c.text, "Splat"))
        .child(super::places::history(root, window, cx));
    let nav = keys::PAGE_KEYS.iter().map(|row| {
        let page = row.action;
        let id = match page {
            Page::Screen => "nav-screen".to_owned(),
            _ => format!("nav-{}", page.name()),
        };
        NavItem::new(id, page.icon(), page.name())
            .hint(keys::page_hint(page))
            .selected(page == shown)
            .on_click(go(cx, move |_| page))
    });
    let nav: Vec<_> = nav.collect();
    let changes = root.app.campaign_content.review.available();
    let review = (changes > 0).then(|| {
        let link = kit::Link::new("rail-campaign-review", format!("{changes} to review")).small();
        kit::h_flex().pl(S).child(link.on_click(go(cx, |root| {
            root.app.open_tab(PageTab::Campaign(CampaignTab::Packages));
            Page::Campaign
        })))
    });
    let switcher = switcher(root, window, cx);
    let (live, slot) = statuses(root, window, cx);
    let top = v_flex()
        .gap(RAIL_ITEM_GAP)
        .child(title)
        .child(kit::gap(XS))
        .child(switcher)
        .child(kit::gap(S))
        .children(nav)
        .children(review)
        .children(live);
    let statuses = div().flex_1().min_h_0();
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
        .child(statuses.child(kit::scroll_column("rail-statuses", slot)))
        .child(lower_group(root, shown, window, cx).flex_none())
}

fn switcher(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> Div {
    let campaigns = &root.app.campaigns;
    let blocked = root.app.blocked_switch();
    let lock = campaigns.lock(blocked).map(str::to_owned);
    let active = campaigns.active_id();
    let mut options: Vec<_> = campaigns
        .labeled_campaigns()
        .map(|(campaign, label)| (Some(campaign.id), label))
        .collect();
    let group = options.len();
    let open = options.iter().find(|(id, _)| id.is_some() && *id == active);
    let label = open.map_or_else(
        || campaigns.switcher_label().to_owned(),
        |open| open.1.clone(),
    );
    options.extend(active.map(|_| (None, "Close campaign".to_owned())));
    let name = format!("Active campaign: {label}");
    let failed = campaigns.switch_error.as_deref().and(active);
    let mut menu = Dropdown::keyed("active-campaign", name, options, active.map(Some))
        .group_at(group)
        .when_some(failed, |menu, id| {
            menu.trigger_label(Some(id), format!("Still open · {label}"))
        })
        .one_line()
        .placeholder(label)
        .small()
        .blocked(lock)
        .lock_when_blocked()
        .on_select(cx.listener(|root, id: &Option<uuid::Uuid>, _, cx| {
            let campaigns = &root.app.campaigns;
            let known = |id| campaigns.all().iter().any(|campaign| campaign.id == id);
            if *id != campaigns.active_id()
                && id.is_none_or(known)
                && campaigns.lock(root.app.blocked_switch()).is_none()
                && root.can_leave_campaign()
            {
                root.app.campaigns.choose(*id);
            }
            cx.notify();
        }));
    if kit::menu::is_open(&"active-campaign".into(), window, cx) {
        let width = (window.viewport_size().width * 0.55).min(theme::READER_MEASURE * 1.5);
        let all = root.app.campaigns.all().iter();
        let lines = all.map(|campaign| format!("{}\n{}", campaign.name, campaign.path.display()));
        menu = menu.compact_choices(width, lines);
        if blocked.is_some() {
            menu = menu.remedies(draft_items(root, cx));
        }
    }
    let add = kit::MenuItem::new("Add campaign");
    let add = add.on_click(cx.listener(|root, _, _, cx| root.add_campaign_in_settings(cx)));
    let menu = layer::in_window(menu.command(add).density(theme::Density::Read));
    div().h(px(SELECTOR_HEIGHT)).flex_none().child(menu)
}

/// The recording line, which stays in view, and everything else that needs the DM.
fn statuses(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (Option<kit::status::StatusLink>, Div) {
    let c = colors();
    // The work that a blocked draft file does not hold, in the words of the close prompt.
    let at_risk = match root.app.recovery.failed() {
        true => root.unsaved_items(),
        false => Vec::new(),
    };
    let at_risk: Vec<_> = at_risk.into_iter().map(|work| work.line).collect();
    let app = &root.app;
    let mut faults = v_flex().gap(RAIL_ITEM_GAP);
    let mut facts = v_flex().gap(RAIL_ITEM_GAP);
    if let Some(reason) = app.campaigns.switch_error.as_deref() {
        let status = Status::new(icons::ERROR, "Switch failed", c.result.error);
        let line = status_link("rail-switch-error", status)
            .hint(format!("{reason} Open Settings to review the campaigns."))
            .show_hint_on_focus();
        faults = faults.child(line.on_click(go(cx, |root| {
            root.app.settings_tab = SettingsTab::Account;
            root.pages.settings.reveal = Some(Reveal::CampaignResults);
            Page::Settings
        })));
    }
    if app.party.reader.connection == Connection::Interrupted {
        let status = Status::new(icons::WARN, "Rolls offline", c.result.error);
        let line = status_link("rail-rolls-offline", status)
            .hint("Lost the D&D Beyond connection. Show recent rolls (Alt+R)")
            .details(live_rolls::open(window, cx));
        faults = faults.child(line.on_click(cx.listener(|root, _, window, cx| {
            live_rolls::toggle(root, true, window, cx);
        })));
    }
    let mut live = None;
    if let Some((status, words, state)) = app.sessions.recording_line() {
        let recording = app.sessions.recording_label();
        let hint = match recording {
            Some(session) => format!(
                "{session} · {state} · Ctrl+Shift+R to stop recording. Open the recording in Session."
            ),
            None => format!("{state} · Open the recording in Session."),
        };
        let shown = Status::new(status.icon, words, theme::color(status.word_color))
            .icon_color(theme::color(status.icon_color));
        let line = status_link("rail-recording", shown)
            .hint(hint)
            .show_hint_on_focus();
        let line = line.on_click(cx.listener(|root, _, _, cx| {
            root.app.sessions.open_live_recording();
            root.show_page(Page::Sessions, cx);
        }));
        if recording.is_some() {
            live = Some(line);
        } else if app.sessions.job_warned() {
            faults = faults.child(line);
        } else {
            facts = facts.child(line);
        }
    }
    if let Some(word) = app.recovery.fault() {
        let errors: Vec<_> = app.recovery.errors().collect();
        let status = Status::new(icons::ERROR, word, c.document.invalid);
        let link = status_link("rail-draft-error", status)
            .hint(format!("{} {}", app.recovery.advice(), errors.join(" ")))
            .show_hint_on_focus();
        let details = super::recovery::fault_details(app, root.copied_draft.as_ref(), cx);
        let details = details.children(at_risk.into_iter().map(secondary_text));
        faults = faults.child(details_on("rail-draft-help", link, details));
    }
    // One menu leads to every draft. Its words say how safe they are.
    let word = if app.editors().iter().any(Work::uncopied) {
        Some("Unsaved changes")
    } else {
        let discarded = || root.has_discarded_drafts().then_some("Discarded drafts");
        app.recovery.progress().or_else(discarded)
    };
    if root.state_retry.is_some_and(|(_, again)| again) {
        let words = "Splat will try to save the window layout again automatically.";
        let status = Status::new(icons::WARN, "Window layout not saved", c.muted);
        let link = status_link("rail-window-error", status).hint(words);
        faults = faults.child(details_on("rail-window-help", link, kit::body_text(words)));
    }
    if let Some((word, reason, color)) = trackers_fault(&app.trackers) {
        let status = Status::new(icons::WARN, word, color);
        let line = status_link("rail-trackers", status)
            .hint(format!("{reason} Open Trackers (Ctrl+T)."))
            .on_click(clicked(cx, |root| pages::trackers::show(root, None)));
        faults = faults.child(line);
    }
    for (status, open) in app.attention() {
        let line = status_link(format!("rail-{}", status.word), Status::of(&status));
        faults = faults.child(line.on_click(clicked(cx, move |root| open(root))));
    }
    let roll = app.rail_roll(&root.ctx);
    if let Some(word) = word {
        facts = facts.child(drafts(root, word, window, cx));
    }
    if let Some(roll) = roll {
        let status = Status::new(icons::DICE, roll.total, c.accent);
        let hint = format!("Show the roll for {}. {}", roll.entry, roll.detail);
        let link = status_link("rail-preview", status).hint(hint);
        let shown = v_flex()
            .min_w_0()
            .child(secondary_text(format!("Roll · {}", roll.entry)).pl(XS))
            .child(details_on(
                "rail-roll-detail",
                link,
                kit::body_text(roll.detail),
            ));
        facts = facts.child(shown);
    }
    (live, faults.child(facts))
}

fn drafts(
    root: &mut SplatRoot,
    word: &'static str,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> impl IntoElement {
    let id = "rail-saved-drafts";
    let status = Status::new(icons::DRAFT, word, colors().document.unsaved);
    let mut menu = kit::StatusMenu::new(id, status).hint("Resume a draft");
    if kit::menu::is_open(&id.into(), window, cx) {
        let mut items = draft_items(root, cx);
        if root.has_discarded_drafts() {
            let item = kit::MenuItem::new("Discarded drafts");
            items.push(item.on_click(clicked(cx, SplatRoot::show_discarded_drafts)));
        }
        if items.is_empty() {
            let item = kit::MenuItem::new("Open the original editor to restore its draft");
            items.push(item.blocked(Some("The editor is not open.")));
        }
        menu = items.into_iter().fold(menu, kit::StatusMenu::item);
    }
    layer::in_window(menu)
}

fn draft_items(root: &mut SplatRoot, cx: &Context<SplatRoot>) -> Vec<kit::MenuItem> {
    let rows = root.unsaved_work().into_iter();
    let rows = rows.filter(|work| !work.name.is_empty());
    rows.map(|work| {
        let item = kit::MenuItem::keyed(work.key.clone(), work.name.clone());
        let item = match &*work.advice {
            "" => item,
            advice => item.detail(advice.to_owned()),
        };
        item.on_click(clicked(cx, move |root| work.open(root)))
    })
    .collect()
}

fn details_on(id: &'static str, link: kit::status::StatusLink, details: Div) -> impl IntoElement {
    layer::in_window(Popover::on_status(id, link, move |_, _| {
        details.max_w(theme::READER_MEASURE).p(S).into_any_element()
    }))
}

fn trackers_fault(
    trackers: &crate::trackers::Trackers,
) -> Option<(&'static str, String, gpui::Hsla)> {
    let c = colors();
    let file = match (&trackers.unreadable, &trackers.rules.unreadable) {
        (Some(_), _) => crate::trackers::ledger::FILE,
        (_, Some(_)) => "A house rule file",
        _ => "",
    };
    if !trackers.in_play() || file.is_empty() && !trackers.due_incomplete() {
        None
    } else if file.is_empty() {
        let reason = "Some notices may be missing.".to_owned();
        Some(("Check rules", reason, c.result.warning))
    } else {
        let reason = format!("{file} cannot be read.");
        Some(("Trackers not read", reason, c.result.error))
    }
}

/// The account's line: two rows high, so a longer status never moves the others.
fn account(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let app = &root.app;
    let (account, state) = (app.settings.account(), app.settings.status());
    if matches!(account, Account::RemovalFailed | Account::Failed) {
        return status_link("rail-account", Status::of(&state))
            .hint("Open Campaigns and account to see what failed and try again.")
            .on_click(cx.listener(|root, _, window, cx| root.open_account(window, cx)))
            .into_any_element();
    }
    let hint = match account {
        Account::SignedOut => "Signed out of D&D Beyond",
        Account::NotConnected => {
            "Not connected to D&D Beyond. Splat works without it. Connect in Settings to read a party."
        }
        Account::Connected => "Connected to D&D Beyond",
        _ => app.settings.problem().unwrap_or(state.word),
    }
    .to_owned();
    let updating = app.party.connected() && app.party.busy();
    let second = updating.then_some("Updating");
    let indent = theme::ICON_SLOT - XS;
    v_flex()
        .id("rail-account")
        .pl(XS)
        .role(Role::Label)
        .aria_label(state.word)
        .aria_description(hint.clone())
        .with_tooltip(hint)
        .min_h(Type::Small.line_px() * 2.0)
        .child(kit::status(&Status::of(&state)))
        .children(second.map(|words| div().pl(indent).child(secondary_text(words))))
        .into_any_element()
}

fn lower_group(
    root: &mut SplatRoot,
    page: Page,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let app = &mut root.app;
    let on_trackers = app.lookup.on_trackers();
    let lookup = app.lookup.drawn() && !on_trackers;
    let lookup = NavToggle::new("nav-lookup", icons::SEARCH, "Lookup", "Ctrl+K", lookup)
        .hint("Search everything, beside this page (Ctrl+K)")
        .on_click(cx.listener(|root, _, window, cx| root.lookup_key(window, cx)));
    let due = app.trackers.due();
    let count = (due > 0).then(|| {
        let count = match due {
            100.. => "99+".to_owned(),
            _ => due.to_string(),
        };
        let due = crate::design::count(due, "notice is", "notices are");
        kit::Button::quiet("nav-first-due", count)
            .name("First due notice")
            .density(theme::Density::Read)
            .compact()
            .reserve_label("0")
            .hint(format!("{due} due. Show the first notice."))
            .on_click(clicked(cx, |root| {
                let first = root.app.trackers.state.due.first();
                if let Some(id) = first.map(|first| first.id.clone()) {
                    pages::trackers::show(root, Some(id));
                }
            }))
    });
    let trackers = NavToggle::new(
        "nav-trackers",
        icons::BELL,
        "Trackers",
        "Ctrl+T",
        on_trackers,
    )
    .count(count)
    .hint(match (app.lookup.place(), on_trackers) {
        (crate::lookup::Place::Arranged, _) => "Finish arranging to open Trackers (Ctrl+T)",
        (_, true) => "Close Trackers (Ctrl+T)",
        _ => "The house rules’ trackers, beside this page (Ctrl+T)",
    })
    .on_click(cx.listener(|root, _, window, cx| {
        root.trackers_key(window, cx);
    }));
    let on_session = app.page == Page::Sessions;
    let waiting = app.notes_gave_way && !on_session;
    let open = app.sessions.notes_open && !on_session;
    let notes = NavToggle::new("nav-notes", icons::DRAFT, "Notes", "Ctrl+J", open)
        .waiting(waiting)
        .hint(if app.campaigns.active_id().is_none() {
            format!("{} (Ctrl+J)", keys::NOTES_SETUP)
        } else if on_session {
            app.sessions.notes_hint()
        } else if waiting {
            "Return to Notes (Ctrl+J)".to_owned()
        } else {
            "Open or close this session’s notes beside the page (Ctrl+J)".to_owned()
        })
        .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx)));
    let settings = NavItem::new("nav-settings", Page::Settings.icon(), Page::Settings.name())
        .hint(Some("Open Settings (Ctrl+,)".to_owned()))
        .selected(page == Page::Settings)
        .on_click(go(cx, |_| Page::Settings));
    let keys = IconButton::new("nav-keys", icons::KEYS, "Keys")
        .hint("Keys of this page and of every page (F1)")
        .toggled(keys::open(window, cx))
        .on_click(cx.listener(|root, _, window, cx| keys::toggle(root, window, cx)));
    let reader = &app.party.reader;
    let connected = reader.signed_in() && app.settings.account() == Account::Connected;
    let rolls = connected.then(|| {
        IconButton::new("nav-rolls", icons::DICE, "Recent rolls")
            .hint(live_rolls::hint(reader))
            .on_click(cx.listener(|root, _, window, cx| live_rolls::toggle(root, true, window, cx)))
    });
    let wide = || div().flex_1().min_w_0();
    let account = kit::h_flex()
        .child(wide().child(account(root, cx)))
        .children(rolls);
    v_flex()
        .gap(RAIL_ITEM_GAP)
        .pt(XS)
        .child(lookup)
        .child(trackers)
        .child(notes)
        .child(kit::h_flex().child(wide().child(settings)).child(keys))
        .child(
            div()
                .pt(XS)
                .h(Type::Small.line_px() * 2.0 + XS)
                .child(account),
        )
}
