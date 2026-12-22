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

pub(crate) fn blocked_reason(reason: Option<&str>) -> Option<AnyElement> {
    reason.map(|words| kit::secondary_text(words.to_owned()).into_any_element())
}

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
    let mut column = kit::v_flex()
        .w_full()
        .pl(S)
        .child(kit::group_heading("Campaigns", all.len(), true))
        .children(blocked_reason(blocked));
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
        let campaign_id = campaign.id;
        let (icon, link) = match &campaign.dndbeyond_campaign_id {
            None => (icons::SYNC_OFF, "Not linked".into()),
            Some(id) => {
                let name = id
                    .parse::<u64>()
                    .ok()
                    .and_then(|id| remote_labels.get(&id))
                    .or(campaign.dndbeyond_campaign_name.as_ref());
                (
                    icons::LINK,
                    name.map_or_else(
                        || format!("Linked to campaign {id}"),
                        |name| format!("Linked to {name}"),
                    ),
                )
            }
        };
        let link_label = kit::text::one_line(Type::Small, c.muted, link.clone()).min_w_0();
        let linked = kit::h_flex()
            .id(id("campaign-link", campaign_id))
            .flex_1()
            .min_w_0()
            .gap(XS)
            .child(kit::icon(icon, Type::Small, c.muted))
            .child(link_label)
            .with_tooltip(link);
        let mut status = kit::h_flex()
            .h(Density::Read.control())
            .gap(S)
            .child(linked);
        let button = |key: &str, text: &'static str| {
            Button::quiet(id(key, campaign_id), text)
                .density(Density::Read)
                .blocked(unwritable)
        };
        let mut actions = kit::h_flex().gap(XS).flex_none();
        if !is_active {
            let open = button("campaign-open", "Open").name(format!("Open {label}"));
            actions = actions.child(open.on_click(kit::clicked(cx, move |r| {
                open_campaign(r, campaign_id);
            })));
        }
        if editing != Some(campaign_id) {
            let edited = campaign.clone();
            let edit = button(
                "campaign-edit",
                root.app.campaigns.details_action(campaign_id),
            )
            .opens_form();
            actions = actions.child(edit.on_click(kit::clicked(cx, move |r| {
                r.app.campaigns.start_edit(&edited, true)
            })));
        }
        let more =
            kit::IconButton::more(id("campaign-more", campaign_id), label).blocked(unwritable);
        let mut menu = MenuButton::icon(id("campaign-menu", campaign_id), more);
        let notice = super::archives::notice(root, campaign_id);
        let age = notice.as_ref().map(|(_, a)| *a);
        let clean = kit::clicked(cx, move |r| super::archives::open(r, campaign_id, age));
        if let Some((words, _)) = notice {
            let count = Status::new(icons::phosphor::FOLDER, words, c.muted);
            let button = button("campaign-archives", "Clean up…")
                .name(format!("Clean up archives in {label}"))
                .on_click(clean);
            status = status.child(kit::status(&count)).child(button);
        } else {
            menu = menu.item(MenuItem::new("Clean up archives…").on_click(clean));
        }
        let remove = kit::clicked(cx, move |r| {
            if list_lock(r).is_none() && r.can_leave_campaign() {
                r.app.campaigns.remove_from_splat(campaign_id);
            }
        });
        actions = actions.child(
            menu.item(
                MenuItem::new("Remove from Splat")
                    .removal()
                    .on_click(remove),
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
        if stacked && !all.is_empty() && session.is_none() && root.app.campaigns.form_open() {
            column = column.child(import_hint(cx));
        }
    }
    column.into_any_element()
}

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

fn add_section(
    root: &mut SplatRoot,
    unwritable: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let importing = root.app.campaigns.import_open();
    if !importing && root.app.campaigns.all().is_empty() {
        root.app.campaigns.set_form_open(true);
        return campaign_form(root, unwritable, cx);
    }
    if !importing && root.app.campaigns.take_focus_name() {
        root.app.campaigns.set_form_open(true);
        root.pages.settings.focus_name = true;
    }
    let open = !importing && root.app.campaigns.form_open();
    let mut section = Section::new("campaign-add-section", "Add campaign", open)
        .blocked(unwritable)
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            if *open {
                root.app.campaigns.focus_add();
            } else {
                root.app.campaigns.set_form_open(false);
            }
        }));
    if open {
        section = section.child(campaign_form(root, unwritable, cx));
    }
    section.into_any_element()
}

pub(crate) fn details_form(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    campaign_form(root, form_lock(root), cx)
}

pub(crate) fn campaign_form(
    root: &mut SplatRoot,
    locked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use crate::SettingsForm::CampaignDetails;
    let focus =
        root.app.campaigns.take_focus_name() | std::mem::take(&mut root.pages.settings.focus_name);
    let c = &root.app.campaigns;
    let (name, path) = c.form_words();
    let editing = c.editing();
    let owner = editing.map_or_else(|| "add".into(), |id| id.to_string());
    let field_id = |prefix: &str| ElementId::Name(format!("{prefix}-{owner}").into());
    let mut title = TextField::new(field_id("campaign_name"), name.to_owned())
        .name("Campaign name")
        .focus(focus)
        .on_change(kit::on_edit(cx, |r, w: &str| {
            r.app.campaigns.set_form_name(w)
        }));
    let mut field = TextField::new(field_id("campaign_folder"), path.to_owned())
        .name("Folder")
        .on_change(kit::on_edit(cx, |r, w: &str| {
            r.app.campaigns.set_form_path(w)
        }));
    let reason = locked.or(c.form_reason_words());
    let form_owner = c.import_id().unwrap_or(&owner);
    let mut form = kit::v_flex()
        .id(ElementId::Name(
            format!("campaign-form-{form_owner}").into(),
        ))
        .w_full()
        .max_w(FORM_WIDTH)
        .pt(XS);
    if editing.is_some() {
        let state = crate::design::Save {
            changed: !c.form_unchanged(),
            waits: reason.map(Into::into),
            ..Default::default()
        };
        let save = kit::SaveBar::new(CampaignDetails.id(), "Save details", &state)
            .key(state.can_save() && campaign_save(root) == Some(CampaignDetails))
            .on_save(kit::clicked(cx, commit))
            .on_discard(kit::clicked(cx, |r| r.app.campaigns.discard_details()))
            .on_cancel(kit::clicked(cx, |r| r.app.campaigns.cancel_form()));
        form = form
            .key_context(super::super::save::scope(CampaignDetails))
            .child(save);
    } else {
        let action = c.add_action();
        let remote = c.import_id().map(str::to_owned);
        let add = move |r: &mut SplatRoot| submit(r, action, remote.as_deref());
        title = match c.existing_name() {
            Some(saved) => TextField::new("campaign_saved_name-add", saved.to_owned())
                .name("Saved campaign name")
                .disabled(true),
            None => title.on_enter(kit::on_act(cx, add.clone())),
        };
        field = field.on_enter(kit::on_act(cx, add.clone()));
        let primary = reason.is_none()
            && !(root.app.page == crate::Page::Settings && root.app.settings.connect_ready());
        let create = Button::primary_when(primary, "campaign-add", action.label())
            .blocked(reason)
            .on_click(kit::clicked(cx, add));
        let first = c.all().is_empty() && !c.import_open();
        let cancel = !first || !name.is_empty() || !path.is_empty();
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
        let hint = if let Some(reason) = reason {
            blocked_reason(Some(reason))
        } else {
            c.form_preview().map(|path| {
                let preview =
                    kit::text::path_line(Type::Small, colors().muted, path.clone()).min_w_0();
                kit::h_flex()
                    .id("campaign-add-preview")
                    .min_w_0()
                    .gap(XS)
                    .child(kit::secondary_text("Will create").flex_none())
                    .child(preview)
                    .with_tooltip(format!("Will create {path}"))
                    .into_any_element()
            })
        };
        form = form.child(kit::button::form_with_hint(exit, hint, create).w_full());
    }
    let browse = kit::clicked(cx, |r| {
        if r.app.campaigns.browse_folder() {
            r.app.campaigns.inspect_folder(&r.ctx);
        }
    });
    let folder = field.with_browse(field_id("campaign-browse"), |b| {
        b.density(Density::Read).on_click(browse)
    });
    form = form
        .child(kit::gap(S))
        .child(kit::field("Campaign name", None, None, title).pb(S))
        .child(kit::field("Folder", None, None, folder).pb(XS));
    if editing.is_some() {
        return form.child(kit::help("If you moved this campaign, choose the folder that now contains its Campaign.md file.")).children(focus.then(||kit::reveal::reveal(kit::reveal::Align::Least))).into_any_element();
    }
    form = form.child(kit::help(crate::campaigns::FOLDER_HELP));
    if !c.import_open() {
        let scope = kit::UndoScope::new("local-campaign-add");
        let clear = kit::acts(
            "local-add",
            &scope,
            c.clear.newest_first(),
            cx,
            |r| &mut r.app.campaigns,
            |c| &mut c.clear,
        );
        form = scope.surface(form).children(clear);
    }
    form.children(c.existing_name().map(|name| {
        kit::help(match c.open_link() {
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

pub(super) fn list_lock(root: &SplatRoot) -> Option<&'static str> {
    root.app.campaigns.list_lock(root.app.blocked_switch())
}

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

pub(crate) fn save_details_key(root: &mut SplatRoot) {
    if campaign_save(root) == Some(crate::SettingsForm::CampaignDetails)
        && !root.app.campaigns.form_unchanged()
    {
        commit(root);
    }
}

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
        root.app
            .dndbeyond
            .record_link(&mut root.app.campaigns, &before, saved);
        root.app
            .open_tab(crate::PageTab::Campaign(crate::CampaignTab::Link));
    }
}

pub(crate) fn form_error_inline(
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let error = root.app.campaigns.error()?.to_owned();
    let mut message = Message::new(Tone::Error, error.clone());
    if let Some(ticket) = root.app.campaigns.copy_offer() {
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

fn open_campaign(root: &mut SplatRoot, id: Uuid) -> bool {
    if root.app.campaigns.active_id() != Some(id)
        && list_lock(root).is_none()
        && root.can_leave_campaign()
    {
        root.app.campaigns.open_campaign(id);
    }
    root.app.campaigns.active_id() == Some(id)
}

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
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.import_open = Some(*open);
        }));
    if !open {
        return section.into_any_element();
    }
    let ddb = &mut root.app.dndbeyond;
    if ddb.wants_first_list() {
        ddb.refresh_list(session.clone(), &root.ctx);
    }
    let refresh = kit::clicked(cx, move |r| {
        r.app.dndbeyond.refresh_list(session.clone(), &r.ctx)
    });
    let button = Button::secondary("ddb-refresh", "Refresh from D&D Beyond")
        .density(Density::Read)
        .blocked(ddb.refreshing().then_some("Already refreshing."))
        .on_click(refresh);
    section = section.child(kit::flex_row().child(button));
    if ddb.refreshing() {
        section = section.child(kit::status(&Status::new(
            icons::BUSY,
            "Reading your D&D Beyond campaigns…",
            c.connection.busy,
        )));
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
    let column = remotes
        .iter()
        .map(|(_, _, name)| f32::from(kit::text::width(window, Type::Strong, name)))
        .fold(0.0, f32::max);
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
            let (title, name) = if current {
                ("Link and folder", format!("Link and folder for {label}"))
            } else {
                ("Open", format!("Open {label} from D&D Beyond"))
            };
            let open = cx.listener(move |r, _, _, cx| {
                if r.app.campaigns.linked_campaign(&remote_id).map(|c| c.id) == Some(owner)
                    && open_campaign(r, owner)
                {
                    r.app.set_campaign_tab(crate::CampaignTab::Link);
                    r.show_page(crate::Page::Campaign, cx);
                }
                cx.notify();
            });
            let button = Button::quiet(("ddb-open", at), title)
                .name(name)
                .hint(format!("Open “{label}” in Link and folder"))
                .blocked(unwritable.filter(|_| !current))
                .on_click(open);
            let linked = kit::text::one_line(Type::Small, c.text, label.clone()).min_w_0();
            row = row.child(
                kit::h_flex()
                    .min_w_0()
                    .gap(XS)
                    .child(kit::icon(icons::LINK, Type::Small, c.muted))
                    .child(linked)
                    .child(button),
            );
        } else if !importing {
            if let Some(local) = &unlinked {
                let remote = remote_id.clone();
                let link = cx.listener(move |r, _, _, cx| {
                    if list_lock(r).is_none()
                        && r.app
                            .campaigns
                            .active_campaign()
                            .is_some_and(|c| c.dndbeyond_campaign_id.is_none())
                    {
                        r.app
                            .dndbeyond
                            .choose_link(&mut r.app.campaigns, Some(remote.clone()));
                        r.app.set_campaign_tab(crate::CampaignTab::Link);
                        r.show_page(crate::Page::Campaign, cx);
                    }
                    cx.notify();
                });
                let button = Button::quiet(("ddb-link", at), format!("Link to {local}"))
                    .name(format!("Link {name} to {local}"))
                    .blocked(unwritable);
                row = row.child(button.on_click(link));
            }
            let add = kit::clicked(cx, move |r| {
                if list_lock(r).is_none() {
                    r.app.campaigns.begin_import(&remote_id, &remote_name);
                    r.pages.settings.reveal = Some(super::Reveal::Import);
                }
            });
            let button = Button::quiet(("ddb-add", at), "Add…")
                .name(format!("Add {name} from D&D Beyond"))
                .blocked(unwritable);
            row = row.child(button.on_click(add));
        }
        section = section.child(row);
        if importing {
            let form = campaign_form(root, unwritable, cx);
            section = section.child(super::revealed(root, super::Reveal::Import, form));
        }
    }
    section.into_any_element()
}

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
