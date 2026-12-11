//! Campaign → Link and folder: the page's lock said once, then one block per
//! value (the session and combat folders, the campaign's folder, its D&D Beyond link), the
//! details form while it is open, and the tab's footer.
use crate::CombatFolder;
use crate::gui::kit::{self, Button, Link, Pane, TextField};
use crate::gui::pages::settings::{self, campaign_list};
use crate::gui::theme::{Density, FORM_WIDTH, L, LIST_MEASURE, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

/// The Undo scope of the page's one pane: its results and its controls share it.
fn scope() -> kit::UndoScope {
    kit::UndoScope::new("campaign-link")
}

pub(super) fn render(
    root: &mut SplatRoot,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let lock = crate::campaigns::Campaigns::link_lock(root.app.blocked_campaign_edit());
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return kit::text(
            Type::Body,
            c.muted,
            "Select a campaign, or add one in Settings.",
        )
        .into_any_element();
    };
    // The footer can register a copy and switch to it. Keep the switch lock there.
    let lines = settings::campaign_lines(
        root,
        false,
        false,
        Some(campaign.id),
        root.app.blocked_switch(),
    );
    let mut column = kit::v_flex().w_full().max_w(LIST_MEASURE).pb(L);
    column = column.children(campaign_list::blocked_reason(lock));
    column = column.child(session_folder(root, lock, cx));
    root.app
        .encounters
        .run_settings_prepare(&root.ctx, &root.app.campaigns);
    for kind in CombatFolder::ALL {
        column = column.child(combat_folder(root, kind, cx));
    }
    column = column.child(kit::rule());
    // The campaign's folder: its block's heading row with Edit details.
    let edited = campaign.clone();
    column = column
        .child(
            kit::h_flex()
                .justify_between()
                .w_full()
                .max_w(FORM_WIDTH)
                .child(kit::group_heading("Folder", 0, false))
                .child(
                    Button::quiet("link-edit-details", "Edit details")
                        .blocked(lock)
                        .on_click(kit::clicked(cx, move |root| {
                            root.app.campaigns.start_edit(&edited, true);
                        })),
                ),
        )
        .child(kit::body_text(campaign.path.display().to_string()))
        .child(kit::status(&campaign_list::folder_status(&campaign.path)))
        .child(kit::gap(S))
        .child(kit::rule());
    column = column.child(dndbeyond(root, lock, cx));
    column = column.child(kit::gap(S));
    let open = root.pages.campaigns.details_open;
    let mut details = kit::QuietSection::new("link-technical", "Technical details")
        .open(open)
        .on_toggle(crate::gui::kit::on_edit(cx, |root, open: &bool| {
            root.pages.campaigns.details_open = *open;
        }));
    if open {
        details = details
            .child(kit::body_text(format!("ID: {}", campaign.id)))
            .child(kit::help("Settings are stored in the campaign manifest."));
    }
    column = column.child(details);
    if root.app.campaigns.editing().is_some() {
        column = column.child(kit::gap(S));
        column = column.child(campaign_list::details_form(root, cx));
    }
    let mut pane = Pane::new("campaign-link")
        .flush()
        .scope(&scope())
        .child(column);
    for line in settings::footer("campaign-link-footer", &scope(), lines, cx) {
        pane = pane.footer(line);
    }
    pane.into_any_element()
}

/// The Session folder's block: its field and help, its save row, and its own messages under it.
fn session_folder(
    root: &mut SplatRoot,
    lock: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let crate::Splat {
        sessions, timeline, ..
    } = &mut root.app;
    let Some((state, _)) = sessions.folder_row(timeline, lock) else {
        return div().into_any_element();
    };
    let lines = sessions.folder_lines(timeline, lock.is_some());
    let field = TextField::new("session_folder", sessions.folder_text().to_owned())
        .name("Folder")
        .disabled(lock.is_some())
        .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
            root.app.sessions.set_folder_text(words);
        }));
    let mut block = kit::v_flex()
        .gap(XS)
        .max_w(FORM_WIDTH)
        .child(kit::group_heading("Session folder", 0, false))
        .child(field)
        .child(kit::help(
            "Inside the campaign folder, unless the path is absolute. A name such as 30 Sessions is fine.",
        ));
    if let Some(folder) = sessions.folder_now() {
        block = block
            .child(kit::help(format!("Now: {}", folder.display())))
            .child(kit::help(
                "Notes, Timeline.md, Templates and Recordings are all here.",
            ));
    }
    let owns_key = campaign_list::campaign_save(root) == campaign_list::CampaignSave::SessionFolder;
    // The page's lock is said once, at the tab's top.
    block = block.child(
        kit::SaveRow::new(crate::SettingsForm::SessionFolder, "Save folder", &state)
            .key(owns_key)
            .discard_locked(lock.is_some())
            .reason_said_above(lock.is_some())
            .on_save(cx.listener(|root, _, _, cx| {
                let crate::Splat {
                    sessions, timeline, ..
                } = &mut root.app;
                sessions.folder_act(timeline, crate::sessions::page::FolderAct::Save);
                cx.notify();
            }))
            .on_discard(cx.listener(|root, _, _, cx| {
                root.app.sessions.discard_folder();
                cx.notify();
            })),
    );
    let messages = kit::messages::lines(
        "session-folder-messages",
        &scope(),
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            let crate::Splat {
                sessions, timeline, ..
            } = &mut root.app;
            sessions.folder_act(timeline, press.id);
            cx.notify();
        }),
    );
    block
        .children(messages)
        .child(kit::gap(S))
        .into_any_element()
}

/// Each combat folder owns its save row, conflict messages and discard Undo.
fn combat_folder(
    root: &mut SplatRoot,
    kind: CombatFolder,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(active) = root.app.campaigns.active_campaign() else {
        return div().into_any_element();
    };
    let form = crate::SettingsForm::CombatFolder(kind);
    let (id, help) = match kind {
        CombatFolder::Runs => (
            "run_folder",
            "Fights are saved here. Inside the campaign folder, unless the path is absolute.",
        ),
        CombatFolder::Encounters => (
            "encounter_folder",
            "New encounters go here, inside the campaign. If you move notes, update links that use their paths.",
        ),
        CombatFolder::Groups => (
            "group_folder",
            "New encounter groups go here, inside the campaign. Existing notes stay where they are.",
        ),
    };
    let heading = kit::heading(
        kit::Heading::Group {
            title: kind.label(),
            count: 0,
        },
        false,
    );
    let mut block = kit::v_flex().gap(XS).max_w(FORM_WIDTH).child(heading);
    let encounters = &mut root.app.encounters;
    let (Some(words), Some(row)) = (
        encounters.folder(kind).map(str::to_owned),
        encounters.folder_row(kind, &active),
    ) else {
        return block
            .child(kit::icon(icons::BUSY, Type::Body, c.connection.busy))
            .into_any_element();
    };
    let closed = encounters.draft_dirty();
    let focus = kind == CombatFolder::Runs && encounters.take_run_folder_focus();
    let lines = encounters.folder_lines(kind, &active);
    let field = TextField::new(
        gpui::ElementId::Name(format!("{id}-{}", active.id).into()),
        words,
    )
    .name(kind.label())
    .disabled(closed)
    .focus(focus)
    .on_change(cx.listener(move |root, words: &str, _, cx| {
        root.app.encounters.set_folder(kind, words);
        cx.notify();
    }));
    let owns_key =
        campaign_list::campaign_save(root) == campaign_list::CampaignSave::CombatFolder(kind);
    let save_active = active.clone();
    block = block.child(field).child(kit::help(help)).child(
        kit::SaveRow::new(
            form,
            format!("Save {}", kind.label().to_lowercase()),
            &row.state,
        )
        .key(owns_key)
        .discard_locked(closed)
        .on_save(cx.listener(move |root, _, _, cx| {
            root.app.encounters.save_folder(kind, &save_active);
            cx.notify();
        }))
        .on_discard(cx.listener(move |root, _, _, cx| {
            root.app.encounters.discard_folder(kind);
            cx.notify();
        })),
    );
    let press_active = active.clone();
    let messages = kit::messages::lines(
        gpui::ElementId::Name(format!("{}-messages", form.id()).into()),
        &scope(),
        lines,
        kit::messages::handler(cx, move |root, press, _, cx| {
            let crate::Splat {
                encounters,
                campaigns,
                ..
            } = &mut root.app;
            encounters.folder_press(kind, &press_active, campaigns, press);
            cx.notify();
        }),
    );
    block
        .children(messages)
        .child(kit::gap(S))
        .into_any_element()
}

/// The D&D Beyond block: its heading row with the link's state, the way to connect, Refresh
/// list, the picker, the linked campaign's facts and its page.
fn dndbeyond(
    root: &mut SplatRoot,
    lock: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (_, session) = root.app.settings.campaign_session();
    {
        let SplatRoot { app, ctx, .. } = root;
        app.dndbeyond
            .link_in_view(session.clone(), &app.campaigns, ctx);
    }
    let ddb = &root.app.dndbeyond;
    let note: AnyElement = if ddb.refreshing() {
        kit::status(&kit::Status::new(
            icons::BUSY,
            "Refreshing…",
            c.connection.busy,
        ))
        .into_any_element()
    } else if session.is_none() {
        kit::secondary_text("Not connected · showing the name saved on this computer")
            .into_any_element()
    } else {
        kit::status(&kit::Status::new(
            icons::ONLINE,
            "Connected",
            c.connection.connected,
        ))
        .into_any_element()
    };
    let mut block = kit::v_flex().items_start().gap(XS).max_w(FORM_WIDTH).child(
        kit::h_flex()
            .gap(S)
            .child(kit::group_heading("D&D Beyond", 0, false))
            .child(note),
    );
    if session.is_none() {
        block = block.child(
            kit::wrapping_row()
                .gap(XS)
                .child(kit::secondary_text("Connect your account in"))
                .child(
                    Link::new("link-open-settings", "Settings")
                        .small()
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.settings_tab = crate::SettingsTab::default();
                            root.app.settings.focus_sign_in();
                            root.show_page(crate::Page::Settings, cx);
                        })),
                )
                .child(kit::secondary_text("to update this link.")),
        );
    }
    let refresh_lock = ddb.link_refresh_lock(lock, session.is_some());
    let refresh_session = session.clone();
    block = block.child(
        Button::secondary("ddb-refresh-list", "Refresh list")
            .density(Density::Read)
            .blocked(refresh_lock)
            .on_click(kit::clicked(cx, move |root| {
                if let Some(session) = refresh_session.clone() {
                    let SplatRoot { app, ctx, .. } = root;
                    app.dndbeyond.refresh_link(session, &app.campaigns, ctx);
                }
            })),
    );
    block = block.children(campaign_list::link_dropdown(root, lock, cx));
    let campaign = root.app.campaigns.active_campaign();
    if let Some(id) = campaign
        .as_ref()
        .and_then(|c| c.dndbeyond_campaign_id.clone())
    {
        let mut facts = kit::wrapping_row().gap(S);
        if let Some(remote) = root.app.dndbeyond.remotes().find(|remote| remote.id == id) {
            if let Some(dm) = remote.dm {
                facts = facts.child(kit::body_text(format!("DM: {dm}")));
            }
            if let Some(count) = remote.players {
                facts = facts.child(kit::body_text(format!("Players: {count}")));
            }
        }
        let url = format!("https://www.dndbeyond.com/campaigns/{id}");
        facts = facts.child(
            Link::new("ddb-open-campaign", "Open D&D Beyond campaign")
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
        block = block.child(facts);
    }
    if root.app.dndbeyond.loaded() && root.app.dndbeyond.remotes().next().is_none() {
        block = block.child(kit::body_text("No campaigns returned for this account."));
    }
    block.into_any_element()
}
