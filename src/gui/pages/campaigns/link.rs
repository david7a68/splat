//! Campaign → Link and folder: the active campaign and its link, then the four
//! folder drafts. The page lock and footer belong to both groups.
use crate::CombatFolder;
use crate::gui::kit::{
    self, Button, HeadingNote, HeadingRow, Link, Pane, TextField, ValueBlock, WithTooltip as _,
};
use crate::gui::pages::settings::{self, campaign_list};
use crate::gui::theme::{L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div,
};

/// The Undo scope of the page's one pane: its results and its controls share it.
fn scope() -> kit::UndoScope {
    kit::UndoScope::new("campaign-link")
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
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
    let identity = if root.app.campaigns.editing_active() {
        ValueBlock::new(HeadingRow::new("Details"), true)
            .field(campaign_list::details_form(root, cx))
            .end()
    } else {
        let edited = campaign.clone();
        let heading = HeadingRow::new("Campaign folder")
            .note(HeadingNote::Status(campaign_list::folder_status(
                &campaign.path,
            )))
            .action(
                Button::quiet("link-edit-details", "Edit details")
                    .blocked(lock)
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.campaigns.start_edit(&edited, true);
                    })),
            );
        ValueBlock::new(heading, true)
            .field(
                kit::v_flex()
                    .gap(XS)
                    .child(kit::text(Type::Heading, c.text, campaign.name.clone()))
                    .child(kit::body_text(campaign.path.display().to_string())),
            )
            .end()
    };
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
    let overview = kit::v_flex()
        .child(identity)
        .child(dndbeyond(
            root,
            campaign.dndbeyond_campaign_id.as_deref(),
            lock,
            cx,
        ))
        .child(kit::gap(S))
        .child(details);
    root.app
        .encounters
        .run_settings_prepare(&root.ctx, &root.app.campaigns);
    let mut folders = kit::v_flex().child(session_folder(root, lock, cx));
    for kind in CombatFolder::ALL {
        folders = folders.child(combat_folder(root, &campaign, kind, cx));
    }
    let (groups, _) = super::form_groups(root.page_width(window, cx), overview, folders);
    let mut pane = Pane::new("campaign-link")
        .flush()
        .scope(&scope())
        .children(campaign_list::blocked_reason(lock))
        .child(groups.pb(L));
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
    let mut field = kit::v_flex()
        .gap(XS)
        .child(field)
        .child(kit::help(
            "Use a folder inside the campaign or an absolute path for notes, Timeline.md, Templates and Recordings.",
        ));
    if let Some(folder) = sessions.folder_now() {
        let path = folder.display().to_string();
        let now = format!("Now: {path}");
        field = field.child(
            kit::h_flex()
                .id("session-folder-now")
                .gap(XS)
                .role(gpui::Role::Label)
                .aria_label(now.clone())
                .child(kit::secondary_text("Now:").flex_none())
                .child(kit::text::path_line(Type::Small, colors().muted, path).min_w_0())
                .with_tooltip(now),
        );
    }
    let owns_key = campaign_list::campaign_save(root) == Some(crate::SettingsForm::SessionFolder);
    // The page's lock is said once, at the tab's top.
    let block = ValueBlock::new(HeadingRow::new("Session folder"), true)
        .field(field)
        .save_row(
            kit::SaveRow::new(crate::SettingsForm::SessionFolder, "Save folder", &state)
                .shared_key(owns_key)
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
    kit::v_flex()
        .key_context(super::super::save::scope(
            crate::SettingsForm::SessionFolder.id(),
        ))
        .gap(S)
        .child(block.end())
        .children(messages)
        .into_any_element()
}

/// Each combat folder owns its save row, conflict messages and discard Undo.
fn combat_folder(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    kind: CombatFolder,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let form = crate::SettingsForm::CombatFolder(kind);
    let (id, help) = match kind {
        CombatFolder::Runs => (
            "run_folder",
            "Use a folder inside the campaign or an absolute path for saved fights.",
        ),
        CombatFolder::Encounters => (
            "encounter_folder",
            "New encounters go here. If you move existing notes, update their path links.",
        ),
        CombatFolder::Groups => (
            "group_folder",
            "New groups go here. Existing notes stay in place.",
        ),
    };
    let block = ValueBlock::new(HeadingRow::new(kind.label()), false);
    let encounters = &mut root.app.encounters;
    let (Some(words), Some(row)) = (
        encounters.folder(kind).map(str::to_owned),
        encounters.folder_row(kind, active),
    ) else {
        return block
            .field(kit::status(&kit::Status::new(
                icons::BUSY,
                "Loading…",
                c.connection.busy,
            )))
            .end()
            .into_any_element();
    };
    let closed = encounters.folder_locked(kind);
    let focus = kind == CombatFolder::Runs && encounters.take_run_folder_focus();
    let lines = encounters.folder_lines(kind, active);
    let field = TextField::new(
        gpui::ElementId::Name(format!("{id}-{}", active.id).into()),
        words,
    )
    .name(kind.label())
    .disabled(closed)
    .focus(focus)
    .on_change(kit::on_edit(cx, move |root, words: &str| {
        root.app.encounters.set_folder(kind, words);
    }));
    let owns_key = campaign_list::campaign_save(root) == Some(form);
    let save_active = active.clone();
    let block = block
        .field(kit::v_flex().gap(XS).child(field).child(kit::help(help)))
        .save_row(
            kit::SaveRow::new(
                form,
                format!("Save {}", kind.label().to_lowercase()),
                &row.state,
            )
            .shared_key(owns_key)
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
    kit::v_flex()
        .key_context(super::super::save::scope(form.id()))
        .gap(S)
        .child(block.end())
        .children(messages)
        .into_any_element()
}

/// The D&D Beyond block: its heading row with the link's state, the way to connect, Refresh
/// list, the picker, the linked campaign's facts and its page.
fn dndbeyond(
    root: &mut SplatRoot,
    linked: Option<&str>,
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
    let state = if ddb.refreshing() {
        kit::Status::new(icons::BUSY, "Refreshing…", c.connection.busy)
    } else if session.is_none() {
        kit::Status::new(icons::OFFLINE, "Not connected", c.connection.offline)
    } else {
        kit::Status::new(icons::ONLINE, "Connected", c.connection.connected)
    };
    let refresh_lock = ddb.link_refresh_lock(lock, session.is_some());
    let refresh_session = session.clone();
    let heading = HeadingRow::new("D&D Beyond")
        .note(HeadingNote::Status(state))
        .action(
            Button::quiet("ddb-refresh-list", "Refresh list")
                .icon(icons::REFRESH)
                .blocked(refresh_lock)
                .on_click(kit::clicked(cx, move |root| {
                    if let Some(session) = refresh_session.clone() {
                        let SplatRoot { app, ctx, .. } = root;
                        app.dndbeyond.refresh_link(session, &app.campaigns, ctx);
                    }
                })),
        );
    let mut block = kit::v_flex().gap(XS);
    if session.is_none() {
        block = block.child(
            kit::wrapping_row()
                .gap(XS)
                .child(kit::secondary_text(if linked.is_some() {
                    "Showing the saved name. Connect in"
                } else {
                    "Connect in"
                }))
                .child(
                    Link::new("link-open-settings", "Settings")
                        .small()
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.settings_tab = crate::SettingsTab::default();
                            root.app.settings.focus_sign_in();
                            root.show_page(crate::Page::Settings, cx);
                        })),
                )
                .child(kit::secondary_text("to update the link.")),
        );
    }
    block = block.children(campaign_list::link_dropdown(root, lock, cx));
    if let Some(id) = linked {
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
    ValueBlock::new(heading, false)
        .field(block)
        .end()
        .into_any_element()
}
