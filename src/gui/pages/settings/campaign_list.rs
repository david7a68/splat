//! The campaign list, the campaign forms and D&D Beyond's import. Campaign → Link and folder
//! draws the details form from here too.
use crate::auth::Session;
use crate::campaigns::AddAction;
use crate::gui::kit::{
    self, Button, Dropdown, MenuButton, MenuItem, Message, Section, Status, TextField, Tone,
    WithTooltip as _,
};
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::*,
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
        Status::new(
            icons::WARN,
            if matches!(path.try_exists(), Ok(false)) {
                "Folder missing"
            } else {
                "Folder unavailable"
            },
            c.result.warning,
        )
    }
}

/// The title action is available for a registered campaign or a broken settings file.
pub(crate) fn reload(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<kit::title::Reload> {
    let campaigns = &root.app.campaigns;
    (!campaigns.all().is_empty() || !campaigns.writable()).then(|| {
        kit::title::Reload::new(
            "campaigns-reload",
            "Reload campaign settings from disk",
            root.app.blocked_switch(),
            kit::clicked(cx, |root| {
                if !root.can_leave_campaign() {
                    return;
                }
                root.app.campaigns.reload_from_disk();
                super::archives::rescan(root);
            }),
        )
    })
}

/// The list: its heading, each campaign's row (its details form under it while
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
    let all: Vec<_> = campaigns
        .labeled_campaigns()
        .map(|(c, label)| (c.clone(), label))
        .collect();
    let remote_labels: std::collections::HashMap<_, _> = root
        .app
        .dndbeyond
        .labeled_remotes()
        .filter_map(|(remote, label)| Some((remote.id.parse::<u64>().ok()?, label)))
        .collect();
    let unwritable = campaigns.list_lock(blocked);
    // Keep the first quiet action's hanging padding inside the scroll area.
    let mut column = kit::v_flex().w_full().pl(S).child(
        kit::h_flex()
            .min_h(Density::Read.control())
            .child(kit::group_heading("Campaigns", all.len(), true)),
    );
    column = column.children(blocked_reason(blocked));
    let active = campaigns.active_id();
    let editing = campaigns.editing();
    for (campaign, label) in &all {
        let is_active = active == Some(campaign.id);
        let mut block = kit::v_flex().flex_1().min_w_0().child(
            kit::wrapping_row()
                .gap(S)
                .child(kit::text(Type::Name, c.text, label.clone()))
                .when(is_active, |line| {
                    line.child(kit::status(&Status::new(icons::OK, "Current", c.text)))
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
            .dndbeyond_campaign_id
            .as_deref()
            .and_then(|id| remote_labels.get(&id.parse::<u64>().ok()?))
            .or(campaign.dndbeyond_campaign_name.as_ref())
            .map(|name| format!("Linked to {name}"))
            .or(campaign
                .dndbeyond_campaign_id
                .as_deref()
                .map(|id| format!("Linked to campaign {id}")))
            .unwrap_or_else(|| "Not linked".to_owned());
        let campaign_id = campaign.id;
        // The scan can change only the contents of this line, never the
        // position of the campaign actions above or the next campaign below.
        let icon = if campaign.dndbeyond_campaign_id.is_some() {
            icons::LINK
        } else {
            icons::SYNC_OFF
        };
        let status = kit::h_flex().h(Density::Read.control()).gap(S).child(
            kit::h_flex()
                .id(id("campaign-link", campaign_id))
                .flex_1()
                .min_w_0()
                .gap(XS)
                .child(kit::icon(icon, Type::Small, c.muted))
                .child(kit::text::one_line(Type::Small, c.muted, link.clone()).min_w_0())
                .with_tooltip(link),
        );
        let mut actions = kit::h_flex().gap(XS).flex_none();
        if !is_active {
            actions = actions.child(
                Button::quiet(id("campaign-open", campaign_id), "Open")
                    .density(Density::Read)
                    .name(format!("Open {label}"))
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
                Button::quiet(
                    id("campaign-edit", campaign_id),
                    root.app.campaigns.details_action(campaign_id),
                )
                .opens_form()
                .density(Density::Read)
                .blocked(unwritable)
                .on_click(kit::clicked(cx, move |root| {
                    root.app.campaigns.start_edit(&edited, true);
                })),
            );
        }
        let more =
            kit::IconButton::more(id("campaign-more", campaign_id), label).blocked(unwritable);
        let menu = MenuButton::icon(id("campaign-menu", campaign_id), more);
        // The notice owns cleanup when present. Otherwise the menu owns it.
        let (status, menu) = match super::archives::notice(root, campaign_id) {
            Some((words, age)) => (
                status
                    .child(kit::status(&Status::new(
                        icons::phosphor::FOLDER,
                        words,
                        c.muted,
                    )))
                    .child(
                        Button::quiet(id("campaign-archives", campaign_id), "Clean up…")
                            .name(format!("Clean up archives in {label}"))
                            .density(Density::Read)
                            .blocked(unwritable)
                            .on_click(kit::clicked(cx, move |root| {
                                super::archives::open(root, campaign_id, Some(age));
                            })),
                    ),
                menu,
            ),
            None => (
                status,
                menu.item(MenuItem::new("Clean up archives…").on_click(kit::clicked(
                    cx,
                    move |root| {
                        super::archives::open(root, campaign_id, None);
                    },
                ))),
            ),
        };
        actions = actions.child(
            menu.item(
                MenuItem::new("Remove from Splat")
                    .removal()
                    .on_click(kit::clicked(cx, move |root| {
                        if list_lock(root).is_none() && root.can_leave_campaign() {
                            root.app.campaigns.remove_from_splat(campaign_id);
                        }
                    })),
            ),
        );
        column = column
            .child(kit::h_flex().gap(L).pt(XS).child(block).child(actions))
            .child(status);
        if editing == Some(campaign_id) {
            column = column.child(details_form(root, cx));
        }
        column = column.child(kit::rule());
    }
    let expanded = root.pages.settings.import_open.unwrap_or(all.is_empty());
    let import_visible = session.is_some() && expanded && root.app.campaigns.import_open();
    let show_add = editing.is_none() && !import_visible;
    if session.is_some() || show_add {
        column = column.child(kit::gap(S));
    }
    if let Some(session) = session.clone() {
        column = column.child(import(root, session, expanded, unwritable, window, cx));
    }
    if show_add {
        column = column.child(add_section(root, unwritable, cx));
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

/// Show the first local form directly unless an unfinished import owns the fields.
fn add_section(
    root: &mut SplatRoot,
    unwritable: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    // A folded import still owns the fields until the DM chooses the local form.
    let importing = root.app.campaigns.import_open();
    if !importing && root.app.campaigns.all().is_empty() {
        root.app.campaigns.set_form_open(true);
        return add_form(root, true, unwritable, cx);
    }
    // The name field's request for the keyboard opens the section.
    if !importing && root.app.campaigns.take_focus_name() {
        root.app.campaigns.set_form_open(true);
        root.pages.settings.focus_name = true;
    }
    let open = !importing && root.app.campaigns.form_open();
    let mut section = Section::new("campaign-add-section", "Add campaign", open)
        .blocked(unwritable)
        .on_toggle(crate::gui::kit::on_edit(cx, |root, open: &bool| {
            if *open {
                root.app.campaigns.focus_add();
            } else {
                root.app.campaigns.set_form_open(false);
            }
        }));
    if open {
        section = section.child(add_form(root, true, unwritable, cx));
    }
    section.into_any_element()
}

/// The local and import forms show the reason or folder preview beside Add.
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
    let first = campaigns.all().is_empty() && !campaigns.import_open();
    let cancel = !first || !name.is_empty() || !path.is_empty();
    let existing = campaigns.existing_name();
    let creation =
        crate::design::layout::Creation::new(locked.or(reason), || campaigns.form_preview());
    let action = campaigns.add_action();
    let remote = campaigns.import_id().map(str::to_owned);
    let enter = {
        let remote = remote.clone();
        move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
            submit(root, action, remote.as_deref());
            cx.notify();
        }
    };
    let name_field = if let Some(saved) = existing {
        TextField::new("campaign_saved_name-add", saved.to_owned())
            .name("Saved campaign name")
            .disabled(true)
    } else {
        TextField::new("campaign_name-add", name.to_owned())
            .name("Campaign name")
            .focus(focus)
            .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
                root.app.campaigns.set_form_name(words);
            }))
            .on_enter(super::act(cx, enter.clone()))
    };
    let folder_field = TextField::new("campaign_folder-add", path.to_owned())
        .name("Folder")
        .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
            root.app.campaigns.set_form_path(words);
        }))
        .on_enter(super::act(cx, enter));
    let connect_ready = root.app.page == crate::Page::Settings && root.app.settings.connect_ready();
    let create = Button::primary_when(
        primary && creation.reason().is_none() && !connect_ready,
        "campaign-add",
        action.label(),
    )
    .blocked(creation.reason())
    .on_click(kit::clicked(cx, move |root| {
        submit(root, action, remote.as_deref());
    }));
    let folder = folder_field.with_browse("campaign-browse-add", |button| {
        button
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                if root.app.campaigns.browse_folder() {
                    root.app.campaigns.inspect_folder(&root.ctx);
                }
            }))
    });
    let exit = cancel.then(|| {
        Button::quiet(
            "campaign-add-cancel",
            if first { "Clear" } else { "Cancel" },
        )
        .on_click(kit::clicked(cx, |root| {
            root.app.campaigns.cancel_form();
            root.app.campaigns.set_form_open(false);
        }))
    });
    let hint = if let Some(reason) = creation.reason() {
        Some(kit::secondary_text(reason).into_any_element())
    } else {
        creation.preview().map(|preview| {
            kit::h_flex()
                .id("campaign-add-preview")
                .min_w_0()
                .gap(XS)
                .child(kit::secondary_text("Will create").flex_none())
                .child(kit::text::path_line(Type::Small, c.muted, preview.to_owned()).min_w_0())
                .with_tooltip(format!("Will create {preview}"))
                .into_any_element()
        })
    };
    let actions = kit::button::form_with_hint(exit, hint, create).w_full();
    let form =
        campaign_form(actions, name_field, folder).child(kit::help(crate::campaigns::FOLDER_HELP));
    let form = if let Some(ticket) = campaigns
        .clear_ticket()
        .filter(|_| !campaigns.import_open())
    {
        let scope = kit::UndoScope::new("local-campaign-add");
        scope.surface(form).child(
            Message::new(Tone::Info, "Cleared the campaign name and folder.").action(
                kit::Undo::new(
                    &scope,
                    None,
                    Button::quiet("campaign-undo-clear", "Undo clear"),
                    super::act(cx, move |root, _, cx| {
                        root.app.campaigns.undo_clear(ticket);
                        cx.notify();
                    }),
                ),
            ),
        )
    } else {
        form
    };
    form.children(existing.map(|name| {
        kit::help(match campaigns.open_link() {
            Some(remote) => {
                format!("Open “{name}” and link it to “{remote}” on D&D Beyond.")
            }
            None => format!(
                "Campaign.md names this campaign {name}. Rename it later with Edit details."
            ),
        })
    }))
    .into_any_element()
}

/// Add, import and details have the same fields and action order. Only details
/// owns a Save key, so its caller sets the key context.
fn campaign_form(actions: impl IntoElement, name_field: TextField, folder: gpui::Div) -> gpui::Div {
    kit::v_flex()
        .w_full()
        .max_w(FORM_WIDTH)
        .pt(XS)
        .child(kit::v_flex().pb(S).child(actions))
        .child(kit::field("Campaign name", None, None, name_field).pb(S))
        .child(kit::field("Folder", None, None, folder).pb(XS))
}

/// The lock of the campaign list's acts (`Campaigns::list_lock`): a blocked campaign change, or
/// settings that cannot be written. Each act that can change the active campaign checks it when
/// it runs, so a form opened before the block cannot commit under it.
pub(super) fn list_lock(root: &SplatRoot) -> Option<&'static str> {
    root.app.campaigns.list_lock(root.app.blocked_switch())
}

/// The save rows and the shortcut use the same owner. Link and folder has several
/// drafts. The details form on Settings is the only one there with a Save.
pub(crate) fn campaign_save(root: &SplatRoot) -> Option<crate::SettingsForm> {
    use crate::SettingsForm::{CampaignDetails, CombatFolder, SessionFolder};
    let campaigns = &root.app.campaigns;
    if !root.pages.save.on_page() {
        return None;
    }
    match root.app.page {
        crate::Page::Settings
            if root.app.settings_tab == crate::SettingsTab::Account
                && root.pages.save.owner([(CampaignDetails, true)]).is_some()
                && campaigns.editing().is_some() =>
        {
            Some(CampaignDetails)
        }
        crate::Page::Campaign if root.app.campaign_tab() == crate::CampaignTab::Link => {
            let forms = campaigns
                .editing_active()
                .then_some(CampaignDetails)
                .into_iter()
                .chain([SessionFolder])
                .chain(crate::CombatFolder::ALL.map(CombatFolder));
            root.pages.save.owner(forms.map(|form| {
                let changed = match form {
                    CampaignDetails => !campaigns.form_unchanged(),
                    _ => form.unsaved(&root.app),
                };
                (form, changed)
            }))
        }
        _ => None,
    }
}

/// Only the details form may call this. An unchanged form has a blocked Save.
pub(crate) fn save_details_key(root: &mut SplatRoot) {
    if campaign_save(root) == Some(crate::SettingsForm::CampaignDetails)
        && !root.app.campaigns.form_unchanged()
    {
        commit(root);
    }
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

fn submit(root: &mut SplatRoot, action: AddAction, remote: Option<&str>) {
    let app = &mut root.app;
    if app.campaigns.editing().is_some()
        || app.campaigns.import_id() != remote
        || app.campaigns.add_action() != action
        || !app.campaigns.import_available(&app.dndbeyond)
    {
        return;
    }
    match action {
        AddAction::Check => app.campaigns.inspect_folder(&root.ctx),
        AddAction::Checking => {}
        AddAction::Open | AddAction::Link | AddAction::Add => commit(root),
    }
}

/// Add campaign or Save details: a new campaign's form closes.
fn commit(root: &mut SplatRoot) {
    if root.app.campaigns.form_reason_words().is_some() || form_lock(root).is_some() {
        return;
    }
    if (editing_in_place(root) || root.can_leave_campaign())
        && let Some(before) = root.app.campaigns.commit_form()
    {
        let saved = root
            .app
            .campaigns
            .active_campaign()
            .and_then(|c| c.dndbeyond_campaign_id);
        root.app.dndbeyond.record_link(&before, saved);
        root.app
            .open_tab(crate::PageTab::Campaign(crate::CampaignTab::Link));
    }
}

/// The save row precedes the campaign name, folder, Browse… and folder help.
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
        }));
    let folder_field = TextField::new(id("campaign_folder", editing), path.to_owned())
        .name("Folder")
        .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
            root.app.campaigns.set_form_path(words);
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
        .shared_key(campaign_save(root) == Some(crate::SettingsForm::CampaignDetails))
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
    let folder = folder_field.with_browse(id("campaign-browse", editing), |button| {
        button
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.campaigns.browse_folder();
            }))
    });
    campaign_form(save, name_field, folder)
        .child(kit::help(
            "If you moved this campaign, choose the folder that now contains its Campaign.md file.",
        ))
        .key_context(crate::gui::pages::save::scope(
            crate::SettingsForm::CampaignDetails,
        ))
        .children(focus.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
        .into_any_element()
}

/// The first campaign's form error, where its page has no footer (`form_error_inline`): a
/// fault with `Add as a new campaign` when the folder is a copy.
pub(crate) fn form_error_inline(
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let error = root.app.campaigns.error()?.to_owned();
    let mut message = Message::new(Tone::Error, error.clone());
    if let Some(ticket) = root.app.campaigns.copy_ticket() {
        let (name, _) = root.app.campaigns.form_words();
        message = message.action(
            Button::secondary("campaign-register-new", "Add as a new campaign")
                .blocked(list_lock(root).or(name.trim().is_empty().then_some("Type a name first.")))
                .on_click(kit::clicked(cx, move |root| {
                    if list_lock(root).is_none() && root.can_leave_campaign() {
                        root.app.campaigns.register_copy_now(ticket);
                    }
                })),
        );
    }
    Some(message.into_any_element())
}

/// `Add from D&D Beyond` (`DndBeyond::show_import`): the account's campaigns, each with Add… or
/// Added, and the import form under the one being added.
fn import(
    root: &mut SplatRoot,
    session: Session,
    open: bool,
    unwritable: Option<&'static str>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut section = Section::new("campaign-import-section", "Add from D&D Beyond", open)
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
                .child(kit::secondary_text("Reading your D&D Beyond campaigns…")),
        );
    }
    let remotes: Vec<_> = root
        .app
        .dndbeyond
        .labeled_remotes()
        .map(|(remote, label)| (remote.id.to_owned(), remote.name.to_owned(), label))
        .collect();
    if root.app.dndbeyond.loaded() && remotes.is_empty() {
        section = section.child(kit::body_text("This account has no campaigns."));
    }
    // Round 27 AN2: one action column, `L` after the widest name, so each Add or Added sits
    // near its name; a name too long for the room left ends in `…`, whole on hover.
    let column = remotes
        .iter()
        .map(|(_, _, name)| f32::from(kit::text::width(window, Type::Strong, name)))
        .fold(0.0, f32::max);
    // The open campaign with no link yet: a remote campaign is offered to it as a link first,
    // and Add… (a second, new campaign) comes after.
    let unlinked = root
        .app
        .campaigns
        .active_campaign()
        .filter(|campaign| campaign.dndbeyond_campaign_id.is_none())
        .and_then(|campaign| root.app.campaigns.campaign_label(campaign.id));
    let linked = root.app.campaigns.linked_labels();
    for (at, (remote_id, remote_name, name)) in remotes.into_iter().enumerate() {
        let added = remote_id.parse::<u64>().ok().and_then(|id| linked.get(&id));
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
        if let Some((owner, label)) = added {
            let owner = *owner;
            let current = root.app.campaigns.active_id() == Some(owner);
            row = row.child(
                kit::h_flex()
                    .min_w_0()
                    .gap(XS)
                    .child(kit::icon(icons::LINK, Type::Small, c.muted))
                    .child(kit::text::one_line(Type::Small, c.text, label.clone()).min_w_0())
                    .child(
                        Button::quiet(
                            ("ddb-open", at),
                            if current { "Link and folder" } else { "Open" },
                        )
                        .name(if current {
                            format!("Link and folder for {label}")
                        } else {
                            format!("Open {label} from D&D Beyond")
                        })
                        .hint(format!("Open “{label}” in Link and folder"))
                        .blocked(unwritable.filter(|_| !current))
                        .on_click(cx.listener(move |root, _, _, cx| {
                            if root.app.campaigns.linked_campaign(&remote_id).map(|c| c.id)
                                != Some(owner)
                            {
                                return;
                            }
                            if root.app.campaigns.active_id() != Some(owner)
                                && list_lock(root).is_none()
                                && root.can_leave_campaign()
                            {
                                root.app.campaigns.open_campaign(owner);
                            }
                            if root.app.campaigns.active_id() == Some(owner) {
                                root.app.set_campaign_tab(crate::CampaignTab::Link);
                                root.show_page(crate::Page::Campaign, cx);
                            }
                            cx.notify();
                        })),
                    ),
            );
        } else if !importing {
            if let Some(local) = &unlinked {
                let remote = remote_id.clone();
                row = row.child(
                    Button::quiet(("ddb-link", at), format!("Link to {local}"))
                        .name(format!("Link {name} to {local}"))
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
            let remote = remote_id.clone();
            row = row.child(
                Button::quiet(("ddb-add", at), "Add…")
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
    let owner = campaign.id;
    let options = choices
        .iter()
        .map(|(id, name, _)| (id.clone(), name.clone()));
    let mut dropdown = Dropdown::keyed(
        id("ddb_link", campaign.id),
        "D&D Beyond campaign link",
        options,
        Some(current),
    );
    for (key, _, reason) in choices {
        if let Some(reason) = reason {
            dropdown = dropdown.blocked_choice(key, reason);
        }
    }
    let dropdown =
        dropdown
            .blocked(blocked)
            .on_select(kit::on_edit(cx, move |root, id: &Option<String>| {
                let SplatRoot { app, .. } = root;
                if app.campaigns.active_id() == Some(owner)
                    && crate::campaigns::Campaigns::link_lock(app.blocked_campaign_edit()).is_none()
                    && app
                        .dndbeyond
                        .link_choices(&app.campaigns)
                        .iter()
                        .any(|(key, _, reason)| key == id && reason.is_none())
                {
                    app.dndbeyond.choose_link(&mut app.campaigns, id.clone());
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
