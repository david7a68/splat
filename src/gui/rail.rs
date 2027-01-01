//! The rail: the campaign switcher, one place per page, the statuses, and the side panels.
use super::{SplatRoot, icons, keys, kit, live_rolls, pages, theme};
use crate::gui::kit::{Dropdown, IconButton, MenuButton, NavItem, Status};
use crate::gui::kit::{clicked, layer, secondary_text, status_link, v_flex};
use crate::gui::theme::TypeFace;
use crate::sessions::Clip;
use crate::{CampaignTab, Page, PageTab, settings::Account, unsaved::Work};
use gpui::{ClickEvent, Context, Div, IntoElement, ParentElement, Pixels};
use gpui::{Styled, Window, div, prelude::*, px};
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

/// Both the keyboard and a pointer press enter the chosen page.
fn go(
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot) -> Page + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, _, window, cx| {
        let page = act(root);
        root.show_page(page, cx);
        window.focus(&root.focus, cx);
    })
}

pub fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<Div> {
    let c = colors();
    // The welcome form belongs to Campaign. Keep the requested page in history.
    let shown = match root.app.content_page() {
        None if root.app.campaigns.all().is_empty() => Page::Campaign,
        Some(Page::Run) => Page::Encounters,
        _ => root.app.page,
    };
    let title = kit::h_flex()
        .justify_between()
        .gap(XS)
        .child(kit::text(Type::Title, c.text, "Splat"))
        .child(super::places::history(root, window, cx));
    // Make room for the longest microphone warning, a package review and Recent actions
    // together. Keep the page targets still as sound comes and goes or a result arrives.
    let recording = root.app.sessions.live.is_some();
    let height = window.viewport_size().height;
    let compact = recording && height < px(super::WINDOW_SIZE.1);
    // Restore full page buttons first. Restore their gaps once there is also room
    // for the package review link, even when it is not yet present.
    let spaced = !recording || height >= px(super::WINDOW_SIZE.1) + theme::MIN_TARGET;
    let nav = keys::PAGE_KEYS.iter().map(|row| {
        let page = row.action;
        let id = match page {
            Page::Screen => "nav-screen".to_owned(),
            _ => format!("nav-{}", page.name()),
        };
        NavItem::new(id, page.icon(), page.name())
            .when(compact, NavItem::compact)
            .when_some(keys::page_hint(page), NavItem::hint)
            .selected(page == shown)
            .on_click(go(cx, move |root| root.asked(page)))
    });
    let nav: Vec<_> = nav.collect();
    let changes = root.app.campaign_content.review.available();
    let review = (changes > 0).then(|| {
        let words = format!("{} to review", crate::design::grouped_number(changes));
        let link = kit::Link::new("rail-campaign-review", words).small();
        kit::h_flex().pl(S).child(link.on_click(go(cx, |root| {
            root.app.open_tab(PageTab::Campaign(CampaignTab::Packages));
            Page::Campaign
        })))
    });
    let switcher = switcher(root, window, cx);
    let (live, slot) = statuses(root, window, cx);
    let top = v_flex()
        .when(spaced, |top| top.gap(RAIL_ITEM_GAP))
        .child(title)
        .child(kit::gap(XS))
        .child(switcher)
        .child(kit::gap(S))
        .children(nav)
        .children(review);
    // The statuses stand together at the foot, over the panels.
    let statuses = v_flex()
        .flex_1()
        .min_h_0()
        .justify_end()
        .py(if compact { XS } else { S });
    let statuses = statuses.children(live.map(|live| div().flex_none().child(live)));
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
        .child(statuses.child(kit::scroll_column("rail-statuses", slot).fit()))
        .child(lower_group(root, shown, window, cx).flex_none())
}

const SWITCHER: &str = "active-campaign";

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
    let mut menu = Dropdown::keyed(SWITCHER, name, options, active.map(Some))
        .group_at(group)
        .when_some(failed, |menu, id| {
            menu.trigger_label(Some(id), format!("Still open · {label}"))
        })
        .placeholder(label)
        .small()
        .blocked(lock.clone())
        .on_select(cx.listener(|root, id: &Option<uuid::Uuid>, window, cx| {
            let campaigns = &root.app.campaigns;
            let known = |id| campaigns.all().iter().any(|campaign| campaign.id == id);
            if *id != campaigns.active_id() && id.is_none_or(known) {
                if root.leave_for_list().is_err() {
                    // The menu opens again and says why the campaign stays.
                    kit::menu::open_popup(SWITCHER, window, cx);
                } else {
                    root.app.campaigns.choose(*id);
                    if root.app.campaigns.active_id() == *id {
                        window.focus(&root.focus, cx);
                    }
                }
            }
            cx.notify();
        }));
    if blocked.is_some() && kit::menu::is_open(&SWITCHER.into(), window, cx) {
        let mut works = root.unsaved_work();
        works.retain(|work| root.app.keeps_campaign(work));
        menu = work_items(works, cx).fold(menu, Dropdown::command);
    }
    let add = kit::MenuItem::new("Add campaign").held(lock.is_some());
    let add = add.on_click(cx.listener(|root, _, _, cx| root.add_campaign_in_settings(cx)));
    let menu = layer::in_window(menu.command(add).density(theme::Density::Read));
    div().h(px(SELECTOR_HEIGHT)).flex_none().child(menu)
}

/// The recording line, which stays in view, and everything else that needs the DM.
fn statuses(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (Option<Div>, Div) {
    let c = colors();
    let work = root.unsaved_work();
    let app = &root.app;
    let mut faults = v_flex().gap(RAIL_ITEM_GAP);
    let mut facts = v_flex().gap(RAIL_ITEM_GAP);
    if app.party.reader.connection == Connection::Interrupted {
        let status = Status::new(icons::WARN, "Rolls offline", c.result.error);
        let line = status_link("rail-rolls-offline", status)
            .hint("Lost the D&D Beyond connection. Show recent rolls (Alt+R)")
            .opens(live_rolls::open(window, cx), icons::INFO);
        faults = faults.child(line.on_click(cx.listener(|root, _, window, cx| {
            live_rolls::toggle(root, true, window, cx);
        })));
    }
    let mut live = None;
    if let Some((clip, state)) = app.sessions.clip_line() {
        let recording = app.sessions.recording_label();
        let hint = match (recording, app.sessions.rail_notice()) {
            (Some(session), _) => format!(
                "{session} · {state} · Ctrl+Shift+R to stop recording. Open the recording in Session."
            ),
            (_, Some(notice)) => {
                let action = if notice.missing() {
                    "Check again in Session."
                } else {
                    "Open Recordings in Session."
                };
                format!("{} · {state} · {action}", notice.subject)
            }
            _ => format!("{state} · Open the recording in Session."),
        };
        let mut shown = pages::sessions::clip_status(clip);
        if clip == Clip::Recording {
            shown.word = state.clone().into();
        }
        let line = status_link("rail-recording", shown).hint(hint);
        let line = line.on_click(cx.listener(|root, _, _, cx| {
            root.app.sessions.open_live_recording();
            root.show_page(Page::Sessions, cx);
        }));
        if let Some(recording) = &app.sessions.live {
            let silence = app.sessions.run_notice().map(|advice| {
                let time = crate::sessions::page::clock(recording.recorder.seconds());
                secondary_text(format!("{time} · {advice}")).px(XS)
            });
            live = Some(v_flex().child(line).children(silence));
        } else if clip == Clip::Warned {
            faults = faults.child(line);
        } else {
            facts = facts.child(line);
        }
    }
    if let Some(word) = app.recovery.fault() {
        let errors: Vec<_> = app.recovery.errors().collect();
        let status = Status::new(icons::ERROR, word, c.document.invalid);
        let link = status_link("rail-draft-error", status).hint(format!(
            "{} {}",
            app.recovery.advice(),
            errors.join(" ")
        ));
        let details = super::recovery::fault_details(app, root.copied.as_ref(), cx);
        let at_risk = work.iter().filter(|row| row.draft_at_risk(app));
        let details = details.children(at_risk.map(|row| secondary_text(row.line.clone())));
        faults = faults.child(details_on("rail-draft-help", link, details));
    }
    if root.state_retry.is_some() {
        let words = "Splat will try to save the window layout again automatically.";
        let status = Status::new(icons::WARN, "Window layout not saved", c.muted);
        let link = status_link("rail-window-error", status).hint(words);
        faults = faults.child(details_on("rail-window-help", link, kit::body_text(words)));
    }
    for (status, hint, open) in app.attention() {
        let line = status_link(format!("rail-{}", status.word), Status::of(&status))
            .when_some(hint, |line, hint| line.hint(hint));
        faults = faults.child(line.on_click(cx.listener(move |root, _, window, cx| {
            open.show(root, window, cx);
            cx.notify();
        })));
    }
    facts = facts.children(drafts(root, work, window, cx));
    (live, faults.child(facts))
}

/// One menu leads to the work that waits for the DM. Its colour warns when a file took no save.
fn drafts(
    root: &SplatRoot,
    mut waiting: Vec<Work>,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<impl IntoElement> {
    waiting.retain(Work::waits);
    let discarded = root.has_discarded_drafts();
    let word = match waiting.len() {
        0 if discarded => "Discarded drafts".to_owned(),
        0 => return None,
        count => crate::design::count(count, "draft", "drafts"),
    };
    let c = colors();
    let failed = root.app.recovery.failed() || waiting.iter().any(|work| work.stuck);
    let color = if failed { c.document.unsaved } else { c.muted };
    let id = "rail-saved-drafts";
    let link = status_link(id, Status::new(icons::DRAFT, word, color));
    let mut menu = MenuButton::status(id, link.hint("Go on with work that is not finished"));
    if kit::menu::is_open(&id.into(), window, cx) {
        let mut items: Vec<_> = work_items(waiting, cx).collect();
        if discarded {
            let item = kit::MenuItem::new("Discarded drafts");
            items.push(item.on_click(clicked(cx, SplatRoot::show_discarded_drafts)));
        }
        menu = items.into_iter().fold(menu, MenuButton::item);
    }
    Some(layer::in_window(menu))
}

fn work_items(works: Vec<Work>, cx: &Context<SplatRoot>) -> impl Iterator<Item = kit::MenuItem> {
    works.into_iter().map(|work| {
        let item = kit::MenuItem::keyed(work.key.clone(), work.label());
        let item = match &*work.advice {
            "" => item,
            advice => item.detail(advice.to_owned()),
        };
        item.on_click(cx.listener(move |root, _, window, cx| {
            work.open(root, window, cx);
            cx.notify();
        }))
    })
}

fn details_on(id: &'static str, link: kit::status::StatusLink, details: Div) -> impl IntoElement {
    layer::in_window(MenuButton::details(id, link, move |_, _| {
        details.max_w(theme::READER_MEASURE).p(S).into_any_element()
    }))
}

/// The account and its state, which lead to the account's settings. A DM who plays without
/// D&D Beyond has no line, but a fight that syncs its sheets says that the account is missing.
fn account(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<impl IntoElement> {
    let app = &root.app;
    let (account, state) = (app.settings.account(), app.settings.status());
    let fight = app
        .encounters
        .run()
        .filter(|run| pages::run::is_running(run));
    let hint = match account {
        Account::NotConnected
            if fight.is_some_and(crate::encounter_run::Run::sync_waits_for_account) =>
        {
            "Connect it to sync the sheets of this fight."
        }
        Account::NotConnected => return None,
        // The form on the page has the same words.
        Account::Failed
            if app.page == Page::Settings && app.settings_tab == crate::SettingsTab::Account =>
        {
            return None;
        }
        Account::RemovalFailed | Account::Failed => {
            "Open Campaigns and account to see what failed and try again."
        }
        Account::Connected | Account::SignedOut => "Open Campaigns and account.",
        _ => app
            .settings
            .problem()
            .unwrap_or("Open Campaigns and account."),
    };
    let updating = app.party.connected() && app.party.reader.loading();
    let word = if updating { "Updating" } else { state.word };
    let line = status_link(
        "rail-account",
        Status {
            word: word.into(),
            ..Status::of(&state)
        },
    );
    let line = line
        .hint(format!("D&D Beyond: {word}. {hint}"))
        .on_click(clicked(cx, |root| root.app.open_sign_in()));
    Some(
        v_flex()
            .child(secondary_text("D&D Beyond").pl(XS))
            .child(line),
    )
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
    let lookup = NavItem::new("nav-lookup", icons::SEARCH, "Lookup")
        .key("Ctrl+K")
        .selected(lookup)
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
            .warns()
            .hint(format!("{due} due. Show the first notice."))
            .on_click(clicked(cx, |root| {
                let first = root.app.trackers.state.due.first();
                if let Some(id) = first.map(|first| first.id.clone()) {
                    pages::trackers::show(root, Some(id));
                }
            }))
    });
    let hint = match (app.lookup.place(), on_trackers) {
        (crate::lookup::Place::Arranged, _) => "Finish arranging to open Trackers (Ctrl+T)",
        (_, true) => "Close Trackers (Ctrl+T)",
        _ => "The house rules’ trackers, beside this page (Ctrl+T)",
    };
    let room = column(window).width(window.viewport_size().width, cx) - S * 2.0;
    let trackers = NavItem::new("nav-trackers", icons::BELL, "Trackers")
        .key("Ctrl+T")
        .selected(on_trackers)
        .count(count, room)
        .hint(hint)
        .on_click(cx.listener(|root, _, window, cx| {
            root.trackers_key(window, cx);
        }));
    let on_session = app.page == Page::Sessions;
    let waiting = app.notes_waiting() && !on_session;
    let open = app.sessions.notes_open && !on_session;
    let notes = NavItem::new("nav-notes", icons::NOTES, "Notes")
        .key("Ctrl+J")
        .selected(open && !waiting)
        .waiting(waiting)
        .hint(if app.campaigns.active_id().is_none() {
            "Notes belong to a campaign (Ctrl+J)".to_owned()
        } else if on_session {
            app.sessions.notes_hint()
        } else if waiting {
            "Return to Notes (Ctrl+J)".to_owned()
        } else if app.page == Page::Screen {
            "Write in What happened, in its tile or beside the page (Ctrl+J)".to_owned()
        } else {
            "Open or close this session’s notes beside the page (Ctrl+J)".to_owned()
        })
        .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx)));
    let settings = NavItem::new("nav-settings", Page::Settings.icon(), Page::Settings.name())
        .hint("Open Settings (Ctrl+,)")
        .selected(page == Page::Settings)
        .on_click(go(cx, |_| Page::Settings));
    let keys = IconButton::new("nav-keys", icons::KEYS, "Keys")
        .hint("Keys of this page and of every page (F1)")
        .selected(keys::open(window, cx))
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
        .child(wide().children(account(root, cx)))
        .children(rolls);
    v_flex()
        .gap(RAIL_ITEM_GAP)
        .pt(XS)
        .children(kit::results::history(window, cx))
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
