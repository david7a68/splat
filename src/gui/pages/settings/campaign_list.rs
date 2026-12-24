use crate::SettingsForm::{self, CampaignDetails, CombatFolder, SessionFolder};
use crate::auth::Session;
use crate::campaigns::AddAction;
use crate::gui::kit::{
    self, Button, MenuButton, MenuItem, Message, Section, Status, TextField, Tone, WithTooltip as _,
};
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::persistence::Campaign;
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement, IntoElement, MouseDownEvent,
    ParentElement, SharedString, Styled, Window, div,
};
use uuid::Uuid;

pub(crate) fn id(prefix: &str, uuid: Uuid) -> ElementId {
    ElementId::Name(SharedString::from(format!("{prefix}-{uuid}")))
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

/// The main act of the page. Before the first campaign, the page shows its form.
pub(crate) fn add_campaign(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<Button> {
    let add = Button::secondary("settings-add-campaign", "Add campaign")
        .opens_form()
        .name("Add another campaign")
        .icon(icons::ADD)
        .blocked(list_lock(root))
        .on_click(kit::clicked(cx, |root| root.app.campaigns.focus_add()));
    (!root.app.campaigns.all().is_empty()).then_some(add)
}

pub(super) fn list(
    root: &mut SplatRoot,
    session: Option<Session>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let campaigns = &root.app.campaigns;
    let all: Vec<_> = campaigns
        .labeled_campaigns()
        .map(|(c, label)| (c.clone(), label))
        .collect();
    let blocked = root.app.blocked_switch();
    let lock = campaigns.lock(blocked);
    let mut column = kit::v_flex()
        .w_full()
        .pl(S)
        .child(kit::group_heading("Campaigns", all.len(), true))
        .children(blocked.map(kit::secondary_text));
    for (campaign, label) in &all {
        column = column.child(row(root, campaign, label, lock, cx));
        if root.app.campaigns.editing() == Some(campaign.id) {
            column = column.child(details_form(root, cx));
        }
        column = column.child(kit::rule());
    }
    let importing = root.app.campaigns.import_open();
    let import_open = root.pages.settings.import_open.unwrap_or(all.is_empty());
    let import_visible = session.is_some() && import_open && importing;
    let show_add = root.app.campaigns.editing().is_none() && !import_visible;
    if session.is_some() || show_add {
        column = column.child(kit::gap(S));
    }
    if let Some(session) = session {
        column = column.child(import(root, session, import_open, lock, window, cx));
    }
    if show_add {
        column = column.child(add_section(root, lock, cx));
    }
    column.into_any_element()
}

/// Each campaign, to open it from a page that needs one.
pub(crate) fn choices(root: &SplatRoot, cx: &Context<SplatRoot>) -> gpui::Div {
    let campaigns = &root.app.campaigns;
    let lock = list_lock(root);
    let one = campaigns.all().len() == 1;
    let choices = campaigns.labeled_campaigns().map(|(campaign, label)| {
        let owner = campaign.id;
        let path = campaign.path.display().to_string();
        let open = Button::primary_when(one, id("no-campaign-open", owner), label.clone())
            .name(format!("Open {label}"))
            .icon(icons::CAMPAIGN)
            .blocked(lock)
            .on_click(kit::clicked(cx, move |root| _ = open_campaign(root, owner)));
        let path = kit::text::path_line(Type::Small, colors().muted, path);
        kit::v_flex()
            .gap(XS)
            .child(kit::button::line([open]))
            .child(path)
    });
    let error = campaigns.switch_error.clone();
    let error = error.map(|error| Message::new(Tone::Error, error));
    kit::v_flex().gap(L).children(choices).children(error)
}

/// One campaign: its name and actions, then its link and spare copies.
fn row(
    root: &SplatRoot,
    campaign: &Campaign,
    label: &str,
    lock: Option<&'static str>,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let campaigns = &root.app.campaigns;
    let campaign_id = campaign.id;
    let is_active = campaigns.active_id() == Some(campaign_id);
    let name = kit::wrapping_row()
        .gap(S)
        .child(kit::text(Type::Name, c.text, label.to_owned()).max_w_full())
        .children(is_active.then(|| kit::status(&Status::new(icons::OK, "Current", c.text))));
    let missing = (!campaign.path.is_dir()).then(|| kit::status(&folder_status(&campaign.path)));
    let error = campaigns.manifest_error(campaign_id);
    let block = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(name)
        .child(
            kit::text::path_line(Type::Small, c.muted, campaign.path.display().to_string())
                .id(id("campaign-path", campaign_id))
                .with_tooltip(campaign.path.display().to_string()),
        )
        .children(missing)
        .children(error.map(|error| kit::text(Type::Small, c.result.error, error.to_owned())));
    let button = |key: &str, text: &'static str| {
        Button::quiet(id(key, campaign_id), text)
            .density(Density::Read)
            .blocked(lock)
    };
    let open = (!is_active).then(|| {
        button("campaign-open", "Open")
            .name(format!("Open {label}"))
            .on_click(kit::clicked(cx, move |r| {
                open_campaign(r, campaign_id);
            }))
    });
    let edit = (campaigns.editing() != Some(campaign_id)).then(|| {
        let edited = campaign.clone();
        button("campaign-edit", campaigns.details_action(campaign_id))
            .opens_form()
            .on_click(kit::clicked(cx, move |r| {
                r.app.campaigns.start_edit(&edited, true)
            }))
    });
    let (icon, link) = match &campaign.dndbeyond_campaign_id {
        None => (icons::SYNC_OFF, "Not linked".into()),
        Some(id) => {
            let ddb = &root.app.dndbeyond;
            let name = ddb.remote(id).map(|remote| ddb.label(remote));
            let name = name.or(campaign.dndbeyond_campaign_name.clone());
            let name = name.unwrap_or_else(|| format!("campaign {id}"));
            (icons::LINK, format!("Linked to {name}"))
        }
    };
    let linked = kit::h_flex()
        .id(id("campaign-link", campaign_id))
        .flex_1()
        .min_w_0()
        .gap(XS)
        .child(kit::icon(icon, Type::Small, c.muted))
        .child(kit::text::one_line(Type::Small, c.muted, link.clone()).min_w_0())
        .with_tooltip(link);
    let mut status = kit::h_flex()
        .h(Density::Read.control())
        .gap(S)
        .child(linked);
    let more = kit::IconButton::more(id("campaign-more", campaign_id), label);
    let popup = id("campaign-menu", campaign_id);
    let mut menu = MenuButton::icon(popup.clone(), more);
    if campaigns.editing() != Some(campaign_id) {
        let edited = campaign.clone();
        let rename = MenuItem::new("Rename…").blocked(lock);
        menu = menu.item(rename.on_click(kit::clicked(cx, move |r| {
            if list_lock(r).is_none() {
                r.app.campaigns.start_edit(&edited, true);
            }
        })));
    }
    let notice = super::archives::notice(root, campaign_id);
    let age = notice.as_ref().map(|(_, age)| *age);
    let clean = kit::clicked(cx, move |r| super::archives::open(r, campaign_id, age));
    if let Some((words, _)) = notice {
        let count = Status::new(icons::phosphor::FOLDER, words, c.muted);
        let button = button("campaign-archives", "Clean up…")
            .name(format!("Clean up archives in {label}"))
            .on_click(clean);
        status = status.child(kit::status(&count)).child(button);
    } else {
        let item = MenuItem::new("Clean up archives…").blocked(lock);
        menu = menu.item(item.on_click(clean));
    }
    menu = menu.item(kit::OpenFile::Folder(campaign.path.clone()).menu_item());
    let path = campaign.path.display().to_string();
    menu = menu.item(MenuItem::new("Copy path").on_click(move |_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone()));
    }));
    let remove = MenuItem::new("Remove from Splat").removal().blocked(lock);
    let menu = menu.item(remove.on_click(kit::clicked(cx, move |r| {
        if r.leave_for_list().is_ok() {
            r.app.campaigns.remove_from_splat(campaign_id);
        }
    })));
    let actions = kit::h_flex()
        .gap(XS)
        .flex_none()
        .children(open)
        .children(edit)
        .child(menu);
    let row = kit::v_flex()
        .child(kit::h_flex().gap(L).pt(XS).child(block).child(actions))
        .child(status);
    kit::menu::row_shortcuts(row, popup).into_any_element()
}

fn add_section(
    root: &mut SplatRoot,
    lock: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let campaigns = &mut root.app.campaigns;
    if !campaigns.import_open() {
        if campaigns.all().is_empty() {
            campaigns.form_open = true;
            return campaign_form(root, lock, cx);
        }
        campaigns.form_open |= campaigns.focus_name;
    }
    let open = !campaigns.import_open() && campaigns.form_open;
    let form = open.then(|| campaign_form(root, lock, cx));
    Section::new("campaign-add-section", "Add campaign", open)
        .blocked(lock)
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            if *open {
                root.app.campaigns.focus_add();
            } else {
                root.app.campaigns.form_open = false;
            }
        }))
        .children(form)
        .into_any_element()
}

pub(crate) fn details_form(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    campaign_form(root, form_lock(root), cx)
}

pub(crate) fn campaign_form(
    root: &mut SplatRoot,
    locked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let focus = std::mem::take(&mut root.app.campaigns.focus_name);
    let c = &root.app.campaigns;
    let (name, path) = c.form_words();
    let editing = c.editing();
    // A folder that holds a campaign gives the name, so the keyboard goes to the next field.
    let named = editing.is_none() && c.existing_name().is_some();
    let owner = editing.map_or_else(|| "add".into(), |id| id.to_string());
    let field_id = |prefix: &str| ElementId::Name(format!("{prefix}-{owner}").into());
    let mut title = TextField::new(field_id("campaign_name"), name.to_owned())
        .name("Campaign name")
        .focus(focus && !named)
        .on_change(kit::on_edit(cx, |r, w: &str| {
            r.app.campaigns.set_form_name(w)
        }));
    let mut field = TextField::new(field_id("campaign_folder"), path.to_owned())
        .name("Folder")
        .focus(focus && named)
        .on_change(kit::on_edit(cx, |r, w: &str| {
            r.app.campaigns.set_form_path(w)
        }));
    let reason = locked.or(c.form_reason_words());
    let form_owner = c.import_id().unwrap_or(&owner);
    let scope = editing.map(|_| super::super::save::scope(CampaignDetails));
    let mut form = if !c.all().is_empty() || c.import_open() {
        let leave = kit::on_act(cx, |root| root.app.campaigns.leave_form());
        kit::pane_step::form(scope.unwrap_or_default(), leave)
    } else {
        kit::v_flex()
    }
    .id(ElementId::Name(
        format!("campaign-form-{form_owner}").into(),
    ))
    .w_full()
    .max_w(FORM_WIDTH)
    .pt(XS);
    let mut actions = None;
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
        form = form.child(save).child(kit::gap(S));
    } else {
        let action = c.add_action();
        let remote = c.import_id().map(str::to_owned);
        let add = move |r: &mut SplatRoot, action| submit(r, action, remote.as_deref());
        // The press moves the keyboard out of Folder, so Splat can read the folder and change the
        // button before the release. The click does what the button said at the press.
        let (enter, click) = (add.clone(), add);
        let enter = move |r: &mut SplatRoot| enter(r, action);
        let click = move |r: &mut SplatRoot, event: &ClickEvent| {
            let pressed = r.pages.settings.pressed.take();
            let mouse = matches!(event, ClickEvent::Mouse(_));
            click(r, pressed.filter(|_| mouse).unwrap_or(action));
        };
        title = match c.existing_name() {
            Some(saved) => TextField::new("campaign_saved_name-add", saved.to_owned())
                .name("Saved campaign name")
                .disabled(true),
            None => title.on_enter(kit::on_act(cx, enter.clone())),
        };
        field = field
            .on_enter(kit::on_act(cx, enter))
            .on_blur(kit::on_act(cx, |r| r.app.campaigns.inspect_folder(&r.ctx)));
        let primary = reason.is_none()
            && !(root.app.page == crate::Page::Settings && root.app.settings.connect_ready());
        let create = Button::primary_when(primary, "campaign-add", action.label())
            .blocked(reason)
            .on_click(kit::on_edit(cx, click));
        // The form of the first campaign has no other state to go back to.
        let first = c.all().is_empty() && !c.import_open();
        let exit = (!first).then(|| {
            Button::quiet("campaign-add-cancel", "Cancel").on_click(kit::clicked(cx, |root| {
                root.app.campaigns.cancel_form();
                root.app.campaigns.form_open = false;
            }))
        });
        let words = c.folder_words();
        let words = reason.map(str::to_owned).or(words);
        let row = match exit {
            Some(exit) => kit::button::form_actions(exit, create),
            None => kit::button::line([create]),
        };
        let words = words.map(|words| {
            let line = kit::secondary_text(words.clone()).id("campaign-add-folder");
            kit::named_target(line, gpui::Role::Status, words)
        });
        // The line keeps its room without words, so no button moves under a press.
        let words = kit::v_flex().min_h(Type::Small.line_px()).children(words);
        let press = cx.listener(move |r, _: &MouseDownEvent, _, _| {
            r.pages.settings.pressed = Some(action);
        });
        let column = kit::v_flex().gap(S).pt(S).capture_any_mouse_down(press);
        actions = Some(column.child(words).child(row));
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
        .child(
            title
                .field("Campaign name", c.name_in_use().map(Into::into), None)
                .pb(S),
        )
        .child(kit::field("Folder", None, None, folder).pb(XS));
    if editing.is_some() {
        return form.child(kit::help("If you moved this campaign, choose the folder that now contains its Campaign.md file.")).children(focus.then(||kit::reveal::reveal(kit::reveal::Align::Least))).into_any_element();
    }
    form = form
        .child(kit::help(crate::campaigns::FOLDER_HELP))
        .children(actions);
    if !c.import_open() {
        form = kit::PaneStop::new("local-campaign-add").surface(form);
    }
    form.into_any_element()
}

pub(crate) fn list_lock(root: &SplatRoot) -> Option<&'static str> {
    root.app.campaigns.lock(root.app.blocked_switch())
}

/// The form of this page that Ctrl+S saves.
pub(crate) fn campaign_save(root: &SplatRoot) -> Option<SettingsForm> {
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
            let changed = |form| match form {
                CampaignDetails => !campaigns.form_unchanged(),
                _ => form.unsaved(&root.app),
            };
            root.pages
                .save
                .owner(forms.map(|form| (form, changed(form))))
        }
        _ => None,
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
        let blocked = root.app.blocked_campaign_edit();
        root.app.campaigns.lock(blocked)
    } else {
        list_lock(root)
    }
}

fn submit(root: &mut SplatRoot, action: AddAction, remote: Option<&str>) {
    let app = &mut root.app;
    if app.campaigns.editing().is_some()
        || app.campaigns.import_id() != remote
        || app.campaigns.add_action() != action
    {
        return;
    }
    if !app.campaigns.ask_when_read(action, &root.ctx) {
        commit(root);
    }
}

/// Choose a folder. A campaign in it opens at once.
pub(crate) fn open_folder(root: &mut SplatRoot) {
    if list_lock(root).is_none() && root.app.campaigns.browse_folder() {
        let waits = root.app.campaigns.ask_when_read(AddAction::Open, &root.ctx);
        if !waits && root.app.campaigns.add_action() == AddAction::Open {
            commit(root);
        }
    }
}

pub(crate) fn commit(root: &mut SplatRoot) {
    let campaigns = &root.app.campaigns;
    let ready = campaigns.form_reason_words().is_none() && !campaigns.form_unchanged();
    if ready
        && form_lock(root).is_none()
        && (editing_in_place(root) || root.leave_for_list().is_ok())
        && let Some(before) = root.app.campaigns.commit_form()
    {
        let app = &mut root.app;
        app.dndbeyond.record_link(&mut app.campaigns, before);
        app.open_tab(crate::PageTab::Campaign(crate::CampaignTab::Link));
    }
}

pub(crate) fn form_error_inline(
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let campaigns = &root.app.campaigns;
    let mut message = Message::new(Tone::Error, campaigns.error()?.to_owned());
    if campaigns.copy_offer() {
        let unnamed = campaigns.form_words().0.trim().is_empty();
        let add = Button::secondary("campaign-register-new", "Add as a new campaign")
            .blocked(list_lock(root).or(unnamed.then_some("Type a name first.")));
        message = message.action(add.on_click(kit::clicked(cx, |root| {
            if root.leave_for_list().is_ok() {
                root.app.campaigns.register_copy();
            }
        })));
    }
    Some(message.into_any_element())
}

pub(crate) fn open_campaign(root: &mut SplatRoot, id: Uuid) -> bool {
    if root.app.campaigns.active_id() != Some(id) && root.leave_for_list().is_ok() {
        root.app.campaigns.choose(Some(id));
    }
    root.app.campaigns.active_id() == Some(id)
}

/// The account's campaigns, each with what the DM can do with it.
fn import(
    root: &mut SplatRoot,
    session: Session,
    open: bool,
    lock: Option<&'static str>,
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
    ddb.refresh_first(Some(&session), &root.ctx);
    let refresh = Button::secondary("ddb-refresh", "Refresh from D&D Beyond")
        .density(Density::Read)
        .blocked(ddb.refreshing().then_some("Already refreshing."))
        .on_click(kit::clicked(cx, move |r| {
            r.app.dndbeyond.refresh(session.clone(), &r.ctx)
        }));
    section = section.child(kit::flex_row().child(refresh));
    if ddb.refreshing() {
        section = section.child(kit::status(&Status::new(
            icons::BUSY,
            "Reading your D&D Beyond campaigns…",
            c.connection.busy,
        )));
    }
    if ddb.loaded && ddb.remotes.is_empty() {
        section = section.child(kit::body_text("This account has no campaigns."));
    }
    let labeled = ddb.remotes.iter().map(|r| (r.clone(), ddb.label(r)));
    let remotes: Vec<_> = labeled.collect();
    let widths = remotes
        .iter()
        .map(|(_, name)| f32::from(kit::text::width(window, Type::Strong, name)));
    let column = widths.fold(0.0, f32::max);
    let campaigns = &root.app.campaigns;
    let unlinked = campaigns.active_campaign();
    let unlinked = unlinked.filter(|campaign| campaign.dndbeyond_campaign_id.is_none());
    let unlinked = unlinked.and_then(|campaign| campaigns.campaign_label(campaign.id));
    for (at, (remote, name)) in remotes.into_iter().enumerate() {
        let campaigns = &root.app.campaigns;
        let importing = campaigns.import_id() == Some(&remote.id);
        let linked = campaigns.linked_campaign(&remote.id).map(|c| c.id);
        let title = kit::text::one_line(Type::Strong, c.text, name.clone());
        let mut row = kit::h_flex().gap(L).min_h(Density::Read.control()).child(
            div()
                .id(("ddb-remote", at))
                .w(gpui::px(column))
                .flex_shrink_1()
                .min_w_0()
                .child(title)
                .with_tooltip(name.clone()),
        );
        if let Some(owner) = linked {
            let label = campaigns.campaign_label(owner).unwrap_or_default();
            let current = campaigns.active_id() == Some(owner);
            let (title, name) = if current {
                ("Link and folder", format!("Link and folder for {label}"))
            } else {
                ("Open", format!("Open {label} from D&D Beyond"))
            };
            let button = Button::quiet(("ddb-open", at), title)
                .name(name)
                .hint(format!("Open “{label}” in Link and folder"))
                .blocked(lock.filter(|_| !current))
                .on_click(cx.listener(move |r, _, _, cx| {
                    if open_campaign(r, owner) {
                        show_link(r, cx);
                    }
                    cx.notify();
                }));
            row = row.child(
                kit::h_flex()
                    .min_w_0()
                    .gap(XS)
                    .child(kit::icon(icons::LINK, Type::Small, c.muted))
                    .child(kit::text::one_line(Type::Small, c.text, label).min_w_0())
                    .child(button),
            );
        } else if !importing {
            if let Some(local) = &unlinked {
                let id = remote.id.clone();
                let button = Button::quiet(("ddb-link", at), format!("Link to {local}"))
                    .name(format!("Link {name} to {local}"))
                    .blocked(lock);
                row = row.child(button.on_click(cx.listener(move |r, _, _, cx| {
                    if list_lock(r).is_none() {
                        let app = &mut r.app;
                        app.dndbeyond
                            .choose_link(&mut app.campaigns, Some(id.clone()));
                        show_link(r, cx);
                    }
                    cx.notify();
                })));
            }
            let button = Button::quiet(("ddb-add", at), "Add…")
                .name(format!("Add {name} from D&D Beyond"))
                .blocked(lock);
            row = row.child(button.on_click(kit::clicked(cx, move |r| {
                if list_lock(r).is_none() {
                    r.app.campaigns.begin_import(&remote.id, &remote.name);
                    r.pages.settings.reveal = Some(super::Reveal::Import);
                }
            })));
        }
        section = section.child(row);
        if importing {
            let form = campaign_form(root, lock, cx);
            section = section.child(super::revealed(root, super::Reveal::Import, form));
        }
    }
    section.into_any_element()
}

fn show_link(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    root.app.set_campaign_tab(crate::CampaignTab::Link);
    root.show_page(crate::Page::Campaign, cx);
}
