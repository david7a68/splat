//! The campaign list, the campaign forms, the remove dialog and D&D Beyond's import. Campaign → Link and folder
//! draws the details form from here too.
use crate::auth::Session;
use crate::gui::kit::{
    self, Button, Dropdown, MenuButton, MenuItem, Message, Section, Status, TextField, Tone,
    WithTooltip as _,
};
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*,
};
use uuid::Uuid;

fn id(prefix: &str, uuid: Uuid) -> ElementId {
    ElementId::Name(SharedString::from(format!("{prefix}-{uuid}")))
}

/// A blocked reason as a line of its own: `Small` muted words.
pub(crate) fn blocked_reason(reason: Option<&str>) -> Option<AnyElement> {
    reason.map(|words| kit::secondary_text(words.to_owned()).into_any_element())
}

/// The folder's state, said only when it matters (a missing folder), or on Link and folder.
pub(crate) fn folder_status(path: &std::path::Path) -> Status {
    let c = colors();
    if path.is_dir() {
        Status::new(icons::OK, "Folder available", c.result.success)
    } else {
        Status::new(icons::WARN, "Folder unavailable", c.result.warning)
    }
}

/// The list: its heading and Reload, each campaign's row (its details form under it while
/// open), the import from D&D Beyond, and the add form.
pub(super) fn list(
    root: &mut SplatRoot,
    session: Option<Session>,
    blocked: Option<&'static str>,
    stacked: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let campaigns = &root.app.campaigns;
    let all = campaigns.all().to_vec();
    let unwritable = campaigns.list_lock(blocked);
    let reload = (!all.is_empty() || !campaigns.writable()).then(|| {
        Button::quiet("campaigns-reload", "Reload from disk")
            .icon(icons::REFRESH)
            .density(Density::Read)
            .hint("Reload campaign settings from disk")
            .blocked(blocked)
            .on_click(kit::clicked(cx, |root| {
                if !root.can_leave_campaign() {
                    return;
                }
                root.app.campaigns.reload_from_disk();
                root.pages.settings.scan = None;
            }))
    });
    let mut column = kit::v_flex().w_full().child(
        kit::h_flex()
            .min_h(Density::Read.control())
            .justify_between()
            .child(kit::group_heading("Campaigns", all.len(), true))
            .children(reload),
    );
    column = column.children(blocked_reason(blocked));
    if all.is_empty() {
        column = column.child(kit::gap(XS)).child(kit::text(
            Type::Body,
            c.muted,
            "No campaign yet. Add one below.",
        ));
    }
    let active = campaigns.active_id();
    let editing = campaigns.editing();
    for campaign in &all {
        let is_active = active == Some(campaign.id);
        let mut block = kit::v_flex().flex_1().min_w_0().child(
            kit::wrapping_row()
                .gap(S)
                .child(kit::text(Type::Name, c.text, campaign.name.clone()))
                .when(is_active, |line| {
                    line.child(kit::status(&Status::new(icons::OK, "Active", c.text)))
                }),
        );
        if !campaign.path.is_dir() {
            block = block.child(
                div()
                    .id(id("campaign-folder", campaign.id))
                    .child(kit::status(&folder_status(&campaign.path)))
                    .with_tooltip(campaign.path.display().to_string()),
            );
        }
        if let Some(error) = root.app.campaigns.manifest_error(campaign.id) {
            block = block.child(kit::text(Type::Small, c.result.error, error.to_owned()));
        }
        let link = campaign
            .dndbeyond_campaign_name
            .as_deref()
            .map(|name| format!("Linked to {name}"))
            .or(campaign
                .dndbeyond_campaign_id
                .as_deref()
                .map(|id| format!("Linked to campaign {id}")))
            .unwrap_or_else(|| "Not linked".to_owned());
        block = block.child(kit::status(&Status::new(
            if campaign.dndbeyond_campaign_id.is_some() {
                icons::LINK
            } else {
                icons::SYNC_OFF
            },
            link,
            c.muted,
        )));
        let campaign_id = campaign.id;
        if let Some((words, age)) = super::archives::notice(root, campaign_id) {
            block = block.child(
                kit::h_flex()
                    .gap(XS)
                    .child(kit::status(&Status::new(
                        icons::phosphor::FOLDER,
                        words,
                        c.muted,
                    )))
                    .child(
                        Button::quiet(id("campaign-archives", campaign_id), "Clean up…")
                            .name(format!("Clean up archives in {}", campaign.name))
                            .density(Density::Read)
                            .blocked(unwritable)
                            .on_click(kit::clicked(cx, move |root| {
                                super::archives::open(root, campaign_id, Some(age));
                            })),
                    ),
            );
        }
        let mut actions = kit::h_flex().gap(XS).flex_none();
        if !is_active {
            actions = actions.child(
                Button::secondary(id("campaign-open", campaign_id), "Open")
                    .density(Density::Read)
                    .name(format!("Make {} the active campaign", campaign.name))
                    .blocked(unwritable)
                    .on_click(kit::clicked(cx, move |root| {
                        if root.can_leave_campaign() {
                            root.app.campaigns.open_campaign(campaign_id);
                        }
                    })),
            );
        }
        if editing != Some(campaign_id) {
            let edited = campaign.clone();
            actions = actions.child(
                Button::quiet(id("campaign-edit", campaign_id), "Edit details")
                    .density(Density::Read)
                    .blocked(unwritable)
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.campaigns.start_edit(&edited, false);
                    })),
            );
        }
        let more = Button::quiet(id("campaign-more", campaign_id), "")
            .icon(icons::EXPAND)
            .name(format!("More actions for {}", campaign.name))
            .blocked(unwritable);
        actions = actions.child(
            MenuButton::new(id("campaign-menu", campaign_id), more)
                .item(
                    MenuItem::new("Clean up archives…").on_click(kit::clicked(cx, move |root| {
                        super::archives::open(root, campaign_id, None);
                    })),
                )
                .item(
                    MenuItem::new("Remove…")
                        .destructive()
                        .on_click(kit::clicked(cx, move |root| {
                            root.app.campaigns.ask_remove(campaign_id);
                        })),
                ),
        );
        column = column.child(
            kit::h_flex()
                .gap(L)
                .min_h(Density::Glance.row() + XS)
                .py(XS)
                .child(block)
                .child(actions),
        );
        if editing == Some(campaign_id) {
            column = column.child(details_form(root, cx));
        }
        column = column.child(kit::rule());
    }
    let campaigns = &root.app.campaigns;
    let forms_closed = campaigns.editing().is_none() && !campaigns.import_open();
    if session.is_some() || forms_closed {
        column = column.child(kit::gap(S));
    }
    if let Some(session) = session.clone() {
        column = column.child(import(root, session, unwritable, window, cx));
    }
    let campaigns = &root.app.campaigns;
    if campaigns.editing().is_none() && !campaigns.import_open() {
        column = column.child(add_section(root, unwritable, window, cx));
        // At first launch the account's own invitation follows the local form directly.
        if stacked && !all.is_empty() && session.is_none() && root.app.campaigns.form_open() {
            column = column.child(import_hint(cx));
        }
    }
    column.into_any_element()
}

/// `To import from D&D Beyond, connect your account first.`, under the open add form in the
/// narrow tab (`DndBeyond::import_hint`).
fn import_hint(cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::wrapping_row()
        .gap(XS)
        .child(kit::body_text("To import from D&D Beyond,"))
        .child(
            kit::Link::new("campaigns-connect-hint", "connect your account").on_click(
                kit::clicked(cx, |root| {
                    super::open_connect(root);
                }),
            ),
        )
        .child(kit::body_text("first."))
        .into_any_element()
}

/// `Add campaign`: a caret section while there are campaigns, else the form itself.
fn add_section(
    root: &mut SplatRoot,
    unwritable: Option<&'static str>,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.campaigns.all().is_empty() {
        root.app.campaigns.set_form_open(true);
        return add_form(root, true, unwritable, cx);
    }
    // The name field's request for the keyboard opens the section.
    if root.app.campaigns.take_focus_name() {
        root.pages.settings.add_open = true;
        root.pages.settings.focus_name = true;
    }
    let open = root.pages.settings.add_open;
    root.app.campaigns.set_form_open(open);
    let mut section = Section::new("campaign-add-section", "Add campaign", open)
        .blocked(unwritable)
        .on_toggle(crate::gui::kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.add_open = *open;
            if *open {
                root.pages.settings.focus_name = true;
            }
        }));
    if open {
        section = section.child(add_form(root, true, unwritable, cx));
    }
    section.into_any_element()
}

/// The add form (and the import form, for the remote campaign it adds): the name, the folder
/// with Browse… and Add campaign on its line, the folder's help, then a kept line with Cancel,
/// the folder Splat will create and the reason Add waits. While a campaign change is blocked
/// (`locked`), Add waits with that reason.
pub(crate) fn add_form(
    root: &mut SplatRoot,
    primary: bool,
    locked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let focus =
        root.app.campaigns.take_focus_name() | std::mem::take(&mut root.pages.settings.focus_name);
    let campaigns = &root.app.campaigns;
    let (name, path) = campaigns.form_words();
    let reason = campaigns.form_reason_words();
    let cancel = reason.is_none() || campaigns.import_open();
    let preview = campaigns.form_preview();
    let name_field = TextField::new("campaign_name-add", name.to_owned())
        .name("Campaign name")
        .focus(focus)
        .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
            root.app.campaigns.set_form_name(words);
        }))
        .on_enter(super::act(cx, |root, _, cx| {
            commit(root);
            cx.notify();
        }));
    let folder_field = TextField::new("campaign_folder-add", path.to_owned())
        .name("Folder")
        .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
            root.app.campaigns.set_form_path(words);
        }))
        .on_enter(super::act(cx, |root, _, cx| {
            commit(root);
            cx.notify();
        }));
    let create = Button::primary_when(primary, "campaign-add", "Add campaign")
        .blocked(locked.or(reason))
        .on_click(kit::clicked(cx, |root| {
            commit(root);
        }));
    let browse = Button::secondary("campaign-browse-add", "Browse…")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root| {
            root.app.campaigns.browse_folder();
        }));
    let mut kept = kit::wrapping_row().gap(S);
    if cancel {
        kept = kept.child(
            Button::quiet("campaign-add-cancel", "Cancel")
                .line_start()
                .on_click(kit::clicked(cx, |root| {
                    root.app.campaigns.cancel_form();
                    root.pages.settings.add_open = false;
                })),
        );
    }
    if let Some(preview) = preview {
        // The whole folder, cut at its start when it does not fit; whole on hover.
        let words = format!("Will create {preview}");
        kept = kept.child(
            div()
                .id("campaign-add-preview")
                .flex_1()
                .min_w_0()
                .child(kit::text::path_line(Type::Small, c.muted, words.clone()))
                .with_tooltip(words),
        );
    }
    if let Some(reason) = locked.or(reason) {
        kept = kept.child(kit::secondary_text(reason));
    }
    kit::v_flex()
        .w_full()
        .max_w(FORM_WIDTH)
        .pt(XS)
        .child(kit::field("Campaign name", None, None, name_field).pb(S))
        .child(
            kit::field(
                "Folder",
                None,
                None,
                kit::h_flex()
                    .gap(S)
                    .child(div().flex_1().min_w_0().child(folder_field))
                    .child(browse)
                    .child(create),
            )
            .pb(XS),
        )
        .child(kit::help(crate::campaigns::FOLDER_HELP))
        .child(kit::help(
            "An existing Campaign.md sets the name. Rename it later with Edit details.",
        ))
        .child(kit::gap(XS))
        .child(kept)
        .into_any_element()
}

/// The lock of the campaign list's acts (`Campaigns::list_lock`): a blocked campaign change, or
/// settings that cannot be written. Each act that can change the active campaign checks it when
/// it runs, so a form opened before the block cannot commit under it.
fn list_lock(root: &SplatRoot) -> Option<&'static str> {
    root.app.campaigns.list_lock(root.app.blocked_switch())
}

/// Which form on screen Ctrl+S saves, among the campaign forms: the one place that decides,
/// for the key and for the `Ctrl+S` shown on a Save button.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CampaignSave {
    /// The open details form's Save details.
    Details,
    /// Link and folder's Save folder.
    SessionFolder,
    /// The first changed combat folder on Link and folder.
    CombatFolder(crate::CombatFolder),
    /// No campaign form on screen.
    Nothing,
}

/// The owner of Ctrl+S now. On Settings, the details form while it is open on the Account tab
/// (on another tab it is not on screen). On Link and folder, the details form while it holds
/// changes, else the first changed folder in page order, else the session folder: an
/// open, unchanged form does not take the key from the folder the DM edits. The add form takes
/// Enter instead.
pub(crate) fn campaign_save(root: &SplatRoot) -> CampaignSave {
    let campaigns = &root.app.campaigns;
    match root.app.page {
        crate::Page::Settings
            if root.app.settings_tab == crate::SettingsTab::Account
                && campaigns.editing().is_some() =>
        {
            CampaignSave::Details
        }
        crate::Page::Campaign if root.app.campaign_tab() == crate::CampaignTab::Link => {
            if campaigns.editing_active() && !campaigns.form_unchanged() {
                CampaignSave::Details
            } else if !root.app.sessions.folder_unsaved()
                && let Some(kind) = root.app.encounters.edited_folder()
            {
                CampaignSave::CombatFolder(kind)
            } else {
                CampaignSave::SessionFolder
            }
        }
        _ => CampaignSave::Nothing,
    }
}

/// Ctrl+S for the details form, while it owns the key (`campaign_save`): its Save details,
/// exactly when its button can. `false`: it does not own the key.
pub(crate) fn save_details_key(root: &mut SplatRoot) -> bool {
    if campaign_save(root) != CampaignSave::Details {
        return false;
    }
    commit(root);
    true
}

/// Editing this campaign in place keeps its drafts. An add, another campaign or a
/// new location can change the folder those drafts belong to.
fn editing_in_place(root: &SplatRoot) -> bool {
    let campaigns = &root.app.campaigns;
    root.app.page == crate::Page::Campaign
        && campaigns.editing_active()
        && campaigns.active_campaign().is_some_and(|active| {
            active.path == std::path::Path::new(campaigns.form_words().1.trim())
        })
}

fn form_lock(root: &SplatRoot) -> Option<&'static str> {
    if editing_in_place(root) {
        root.app
            .campaigns
            .list_lock(crate::campaigns::Campaigns::link_lock(
                root.app.blocked_campaign_edit(),
            ))
    } else {
        list_lock(root)
    }
}

/// Add campaign or Save details: a new campaign's form closes.
fn commit(root: &mut SplatRoot) {
    if root.app.campaigns.form_reason_words().is_some() || form_lock(root).is_some() {
        return;
    }
    if (editing_in_place(root) || root.can_leave_campaign()) && root.app.campaigns.commit_form() {
        root.pages.settings.add_open = false;
    }
}

/// The details form of the campaign being edited: its name, its folder with Browse…, the
/// folder's help, then a save row (its state and Discard or Cancel; Save details at the right).
/// While a campaign change is blocked (`locked`), Save details waits with that reason.
pub(crate) fn details_form(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let locked = form_lock(root);
    let focus = root.app.campaigns.take_focus_name();
    let campaigns = &root.app.campaigns;
    let editing = campaigns.editing().unwrap_or_default();
    let (name, path) = campaigns.form_words();
    let unchanged = campaigns.form_unchanged();
    let reason = campaigns.form_reason_words();
    let name_field = TextField::new(id("campaign_name", editing), name.to_owned())
        .name("Campaign name")
        .focus(focus)
        .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
            root.app.campaigns.set_form_name(words);
            root.app.campaigns.details_edited();
        }));
    let folder_field = TextField::new(id("campaign_folder", editing), path.to_owned())
        .name("Folder")
        .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
            root.app.campaigns.set_form_path(words);
            root.app.campaigns.details_edited();
        }));
    let mut state = crate::design::DraftState::new(
        crate::design::save_row::DraftOrigin::Saved,
        if unchanged {
            crate::design::save_row::Changed::No
        } else {
            crate::design::save_row::Changed::Yes
        },
        crate::design::save_row::Primary::Draft,
    )
    .cancels(None);
    if let Some(why) = locked.or(reason) {
        state = state.waits(why);
    }
    let save = kit::SaveRow::new(crate::SettingsForm::CampaignDetails, "Save details", &state)
        .shared_key(campaign_save(root) == CampaignSave::Details)
        .on_save(cx.listener(|root, _, _, cx| {
            commit(root);
            cx.notify();
        }))
        .on_discard(cx.listener(|root, _, _, cx| {
            root.app.campaigns.discard_details();
            cx.notify();
        }))
        .on_cancel(cx.listener(|root, _, _, cx| {
            root.app.campaigns.cancel_form();
            cx.notify();
        }));
    kit::v_flex()
        .w_full()
        .max_w(FORM_WIDTH)
        .pt(XS)
        .child(kit::field("Campaign name", None, None, name_field).pb(S))
        .child(
            kit::field(
                "Folder",
                None,
                None,
                kit::h_flex()
                    .gap(S)
                    .child(div().flex_1().min_w_0().child(folder_field))
                    .child(
                        Button::secondary(id("campaign-browse", editing), "Browse…")
                            .density(Density::Read)
                            .on_click(kit::clicked(cx, |root| {
                                root.app.campaigns.browse_folder();
                                root.app.campaigns.details_edited();
                            })),
                    ),
            )
            .pb(XS),
        )
        .child(kit::help(crate::campaigns::FOLDER_HELP))
        .child(save)
        .children(focus.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
        .into_any_element()
}

/// The first campaign's form error, where its page has no footer (`form_error_inline`): a
/// fault with `Register as a new campaign` when the folder is a copy.
pub(crate) fn form_error_inline(
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let error = root.app.campaigns.error()?.to_owned();
    let mut message = Message::new(Tone::Error, error.clone());
    if error.contains("registered at another folder") {
        let (name, _) = root.app.campaigns.form_words();
        message = message.action(
            Button::secondary("campaign-register-new", "Register as a new campaign")
                .blocked(list_lock(root).or(name.trim().is_empty().then_some("Type a name first.")))
                .on_click(kit::clicked(cx, |root| {
                    if list_lock(root).is_none() && root.can_leave_campaign() {
                        root.app.campaigns.register_copy_now();
                    }
                })),
        );
    }
    Some(message.into_any_element())
}

/// The remove dialog, while it is open (`Campaigns::remove_dialog`).
pub(crate) fn remove_dialog(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let campaign = root.app.campaigns.removing()?;
    Some(
        kit::Dialog::new("remove_campaign", format!("Remove {}?", campaign.name))
            .child(kit::body_text("Splat forgets this campaign. Its encounters, runs and D&D Beyond link stay in its folder. To use it again, add the folder back.",
            ))
            .child(kit::secondary_text(campaign.path.display().to_string(),
            ))
            .destructive(
                Button::destructive("remove-campaign-confirm", "Remove from Splat").on_click(
                    kit::clicked(cx, |root| {
                        if root.can_leave_campaign() { root.app.campaigns.remove_confirmed(); }
                    }),
                ),
            )
            .action(
                Button::secondary("remove-campaign-keep", "Keep the campaign").on_click(
                    kit::clicked(cx, |root| {
                        root.app.campaigns.keep_campaign();
                    }),
                ),
            )
            .on_escape(super::act(cx, |root, _, cx| {
                root.app.campaigns.keep_campaign();
                cx.notify();
            }))
            .into_any_element(),
    )
}

/// `Add from D&D Beyond` (`DndBeyond::show_import`): the account's campaigns, each with Add… or
/// Added, and the import form under the one being added.
fn import(
    root: &mut SplatRoot,
    session: Session,
    unwritable: Option<&'static str>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let open = root
        .pages
        .settings
        .import_open
        .unwrap_or_else(|| root.app.campaigns.all().is_empty());
    let mut section = Section::new("campaign-import-section", "Add from D&D Beyond", open)
        .blocked(unwritable)
        .on_toggle(crate::gui::kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.import_open = Some(*open);
        }));
    if !open {
        return section.into_any_element();
    }
    {
        let SplatRoot { app, ctx, .. } = root;
        if app.dndbeyond.wants_first_list() {
            app.dndbeyond.refresh_list(session.clone(), ctx);
        }
    }
    let refreshing = root.app.dndbeyond.refreshing();
    let refresh_session = session.clone();
    // At its words' width: the section's column would stretch it.
    section = section.child(
        kit::flex_row().child(
            Button::secondary("ddb-refresh", "Refresh from D&D Beyond")
                .density(Density::Read)
                .blocked(refreshing.then_some("Already refreshing."))
                .on_click(kit::clicked(cx, move |root| {
                    let SplatRoot { app, ctx, .. } = root;
                    app.dndbeyond.refresh_list(refresh_session.clone(), ctx);
                })),
        ),
    );
    if refreshing {
        section = section.child(
            kit::h_flex()
                .gap(S)
                .child(kit::icon(icons::BUSY, Type::Small, c.connection.busy))
                .children(blocked_reason(Some("Already refreshing."))),
        );
    }
    let remotes: Vec<(String, String)> = root
        .app
        .dndbeyond
        .remotes()
        .map(|remote| (remote.id.to_owned(), remote.name.to_owned()))
        .collect();
    if root.app.dndbeyond.loaded() && remotes.is_empty() {
        section = section.child(kit::body_text("No campaigns returned for this account."));
    }
    // Round 27 AN2: one action column, `L` after the widest name, so each Add or Added sits
    // near its name; a name too long for the room left ends in `…`, whole on hover.
    let column = remotes
        .iter()
        .map(|(_, name)| f32::from(kit::text::width(window, Type::Strong, name)))
        .fold(0.0, f32::max);
    // The open campaign with no link yet: a remote campaign is offered to it as a link first,
    // and Add… (a second, new campaign) comes after.
    let unlinked = root
        .app
        .campaigns
        .active_campaign()
        .filter(|campaign| campaign.dndbeyond_campaign_id.is_none());
    for (at, (remote_id, name)) in remotes.into_iter().enumerate() {
        let added = root.app.campaigns.is_added(&remote_id);
        let importing = root.app.campaigns.importing(&remote_id);
        let mut row = kit::h_flex().gap(L).min_h(Density::Read.control()).child(
            div()
                .id(("ddb-remote", at))
                .w(gpui::px(column))
                .flex_shrink_1()
                .min_w_0()
                .child(kit::text::one_line(Type::Strong, c.text, name.clone()))
                .with_tooltip(name.clone()),
        );
        if added {
            row = row.child(kit::status(&Status::new(icons::OK, "Added", c.muted)));
        } else if !importing {
            if let Some(local) = &unlinked {
                let remote = remote_id.clone();
                row = row.child(
                    Button::secondary(("ddb-link", at), format!("Link to {}", local.name))
                        .name(format!("Link {name} to {}", local.name))
                        .blocked(unwritable)
                        .on_click(cx.listener(move |root, _, _, cx| {
                            // The campaign open at the press, while it still has no link.
                            let unlinked_now = root
                                .app
                                .campaigns
                                .active_campaign()
                                .is_some_and(|open| open.dndbeyond_campaign_id.is_none());
                            if list_lock(root).is_none() && unlinked_now {
                                let SplatRoot { app, .. } = root;
                                app.dndbeyond
                                    .choose_link(&mut app.campaigns, Some(remote.clone()));
                                // The link's result, with its Undo, is Link and folder's.
                                app.set_campaign_tab(crate::CampaignTab::Link);
                                root.show_page(crate::Page::Campaign, cx);
                            }
                            cx.notify();
                        })),
                );
            }
            let (remote, remote_name) = (remote_id.clone(), name.clone());
            row = row.child(
                Button::secondary(("ddb-add", at), "Add…")
                    .name(format!("Add {name} from D&D Beyond"))
                    .blocked(unwritable)
                    .on_click(kit::clicked(cx, move |root| {
                        if list_lock(root).is_none() {
                            root.app.campaigns.begin_import(&remote, &remote_name);
                            root.pages.settings.reveal = Some(super::Reveal::Import);
                        }
                    })),
            );
        }
        section = section.child(row);
        if importing {
            let form = add_form(root, true, unwritable, cx);
            section = section.child(super::revealed(root, super::Reveal::Import, form));
        }
    }
    section.into_any_element()
}

/// The D&D Beyond link's picker (`DndBeyond::show_link`), for Link and folder.
pub(crate) fn link_dropdown(
    root: &SplatRoot,
    blocked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let campaign = root.app.campaigns.active_campaign()?;
    let choices = root.app.dndbeyond.link_choices(&root.app.campaigns);
    let current = campaign.dndbeyond_campaign_id.clone();
    let chosen = choices.iter().position(|(id, _, _)| *id == current);
    let names: Vec<SharedString> = choices
        .iter()
        .map(|(_, name, _)| SharedString::from(name.clone()))
        .collect();
    let locks: Vec<(usize, &'static str)> = choices
        .iter()
        .enumerate()
        .filter_map(|(at, (_, _, lock))| lock.map(|lock| (at, lock)))
        .collect();
    let ids: Vec<(Option<String>, bool)> = choices
        .into_iter()
        .map(|(id, _, lock)| (id, lock.is_some()))
        .collect();
    // A campaign already linked elsewhere is a blocked choice with its reason on its row, as
    // `Dropdown::blocked` draws it.
    let keys = ids
        .iter()
        .map(|(id, _)| format!("{id:?}"))
        .collect::<Vec<_>>();
    let mut dropdown = Dropdown::keyed(
        id("ddb_link", campaign.id),
        "D&D Beyond campaign link",
        keys.into_iter().zip(names),
        chosen,
    );
    for (at, lock) in locks {
        dropdown = dropdown.blocked_choice(at, lock);
    }
    let dropdown = dropdown
        // The picker fills the campaign column, which narrows beside the folder forms.
        .blocked(blocked)
        .on_select(cx.listener(move |root, index: &usize, _, cx| {
            if let Some((id, locked)) = ids.get(*index)
                && !locked
            {
                let SplatRoot { app, .. } = root;
                app.dndbeyond.choose_link(&mut app.campaigns, id.clone());
                cx.notify();
            }
        }));
    // A link is an act on the campaign with its own Undo, not a form: it does not wait for a
    // Save, and says so beside it.
    Some(
        kit::v_flex()
            .gap(XS)
            .child(dropdown)
            .child(kit::help(format!(
                "{} Each change has Undo.",
                kit::APPLIES_AT_ONCE
            )))
            .into_any_element(),
    )
}
