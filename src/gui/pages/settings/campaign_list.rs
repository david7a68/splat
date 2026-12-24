use crate::SettingsForm::{self, CombatFolder, SessionFolder};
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
        .child(kit::group_heading("Campaigns", all.len(), true))
        .children(blocked.map(kit::secondary_text));
    for (campaign, label) in &all {
        column = column.child(row(root, campaign, label, lock, cx));
        column = column.child(kit::rule());
    }
    let importing = root.app.campaigns.import_open();
    let import_open = root.pages.settings.import_open.unwrap_or(all.is_empty());
    let import_visible = session.is_some() && import_open && importing;
    let show_add = !import_visible;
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
    root: &mut SplatRoot,
    campaign: &Campaign,
    label: &str,
    lock: Option<&'static str>,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let campaign_id = campaign.id;
    let title = name(root, campaign, Type::Name, label, "campaign-more", cx);
    let root = &*root;
    let campaigns = &root.app.campaigns;
    let is_active = campaigns.active_id() == Some(campaign_id);
    let title = kit::wrapping_row()
        .gap(S)
        .child(title)
        .children(is_active.then(|| kit::status(&Status::new(icons::OK, "Current", c.text))));
    let missing = (!campaign.path.is_dir()).then(|| {
        let status = kit::status(&folder_status(&campaign.path));
        let line = kit::wrapping_row().gap_x(S).child(status);
        line.child(folder_button(root, campaign_id, cx))
    });
    let error = campaigns.manifest_error(campaign_id);
    let block = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(title)
        .child(
            kit::text::path_line(Type::Small, c.muted, campaign.path.display().to_string())
                .id(id("campaign-path", campaign_id))
                .with_tooltip(campaign.path.display().to_string()),
        )
        .children(missing)
        .children(folder_refusal(root, campaign))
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
    let named = campaign.clone();
    let rename = MenuItem::new("Rename…").blocked(rename_lock(root, campaign));
    let rename = rename.on_click(kit::clicked(cx, move |r| start_rename(r, &named)));
    let mut menu = MenuButton::icon(popup.clone(), more).item(rename);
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
    let actions = kit::h_flex().gap(XS).flex_none().children(open).child(menu);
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
    let held = root.app.campaigns.held_form().map(|name| {
        let show = kit::clicked(cx, |root| root.app.campaigns.focus_add());
        kit::pane_step::held_form("campaign-held", "campaign", name, show)
    });
    let section = Section::new("campaign-add-section", "Add campaign", open)
        .blocked(lock)
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            if *open {
                root.app.campaigns.focus_add();
            } else {
                root.app.campaigns.form_open = false;
            }
        }))
        .children(form);
    let column = kit::v_flex().w_full().children(held);
    column.child(section).into_any_element()
}

/// The name of a campaign in a field, until the DM presses Enter or another place.
pub(crate) struct Rename {
    campaign: Uuid,
    /// The name when the DM started. Another program can change it.
    from: String,
    name: String,
    focus: bool,
    refused: Option<String>,
}

/// Make the name a field, with its words selected.
pub(crate) fn start_rename(root: &mut SplatRoot, campaign: &Campaign) {
    root.pages.settings.rename = Some(Rename {
        campaign: campaign.id,
        from: campaign.name.clone(),
        name: campaign.name.clone(),
        focus: true,
        refused: None,
    });
}

/// Why the name of a campaign cannot change now.
pub(crate) fn rename_lock(root: &SplatRoot, campaign: &Campaign) -> Option<&'static str> {
    let missing = (!campaign.path.is_dir()).then_some("Choose the new folder first.");
    name_lock(root).or(missing)
}

/// A campaign's name, or the field for another one: Enter or a press outside saves it, and Escape
/// keeps the old name. Then the keyboard is on the button `back` again.
pub(crate) fn name(
    root: &mut SplatRoot,
    campaign: &Campaign,
    ty: Type,
    label: &str,
    back: &'static str,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let owner = campaign.id;
    let rename = &mut root.pages.settings.rename;
    let Some(form) = rename.as_mut().filter(|form| form.campaign == owner) else {
        let name = kit::text(ty, colors().text, label.to_owned());
        return name.max_w_full().into_any_element();
    };
    let focus = std::mem::take(&mut form.focus);
    let campaigns = &root.app.campaigns;
    let same = || campaigns.same_name(&form.name, Some(owner));
    let warning = form.refused.clone().or_else(same);
    let end = |save: bool| {
        kit::on_window_act(cx, move |root, window, cx| {
            if save {
                save_name(root, true);
            } else {
                root.pages.settings.rename = None;
            }
            if root.pages.settings.rename.is_none() {
                kit::pane_step::request(id(back, owner), window, cx);
            }
            cx.notify();
        })
    };
    let field = TextField::new(id("campaign-name", owner), form.name.clone())
        .name("Campaign name")
        .text_type(ty)
        .focus_selected(focus)
        .warning(warning.clone().map(Into::into))
        .on_change(kit::on_edit(cx, |root, words: &str| {
            if let Some(form) = &mut root.pages.settings.rename {
                form.name = words.to_owned();
                form.refused = None;
            }
        }))
        .on_enter(end(true))
        .on_escape(end(false))
        .on_blur(kit::on_window_act(cx, |root, window, cx| {
            if window.is_window_active() {
                save_name(root, false);
                cx.notify();
            }
        }));
    let warning = warning.map(|words| Message::new(Tone::Warning, words).small());
    kit::v_flex()
        .gap(XS)
        .w(FORM_WIDTH)
        .max_w_full()
        .child(field)
        .children(warning)
        .into_any_element()
}

/// Save the name in the field. A refused name stays there with the reason. A press outside an empty
/// field keeps the old name.
fn save_name(root: &mut SplatRoot, enter: bool) {
    let Some(mut form) = root.pages.settings.rename.take() else {
        return;
    };
    let name = form.name.trim();
    if name == form.from || name.is_empty() && !enter {
        return;
    }
    let locked = name_lock(root).map(str::to_owned);
    let campaigns = &mut root.app.campaigns;
    let saved = locked.map_or_else(|| campaigns.rename(form.campaign, &form.from, name), Err);
    if let Err(why) = saved {
        // The DM read the name that the file has now, so the next Enter takes its place.
        if let Some(now) = campaigns.campaign(form.campaign) {
            form.from.clone_from(&now.name);
        }
        form.refused = Some(why);
        root.pages.settings.rename = Some(form);
    }
}

/// The name of a campaign can change while its other forms wait.
fn name_lock(root: &SplatRoot) -> Option<&'static str> {
    root.app.campaigns.lock(root.app.blocked_campaign_edit())
}

/// The next step for a campaign whose folder is not where it was.
pub(crate) fn folder_button(root: &SplatRoot, owner: Uuid, cx: &Context<SplatRoot>) -> Button {
    Button::quiet(id("campaign-find", owner), "Choose the new folder…")
        .density(Density::Read)
        .blocked(list_lock(root))
        .on_click(kit::clicked(cx, move |root| find_folder(root, owner)))
}

pub(crate) fn find_folder(root: &mut SplatRoot, owner: Uuid) {
    if list_lock(root).is_none()
        && let Some(folder) = crate::hermetic::pick_folder(None)
    {
        let left = root.leave_for_list().map_err(str::to_owned);
        let follow = |()| root.app.campaigns.follow_folder(owner, &folder);
        let why = left.and_then(follow).err();
        root.pages.settings.refused_folder = why.map(|why| (owner, why));
    }
}

/// Why Splat did not take the folder that the DM chose, while the campaign has none.
pub(crate) fn folder_refusal(root: &SplatRoot, campaign: &Campaign) -> Option<Message> {
    let (owner, why) = root.pages.settings.refused_folder.as_ref()?;
    let shows = *owner == campaign.id && !campaign.path.is_dir();
    shows.then(|| Message::new(Tone::Warning, why.clone()).small())
}

pub(crate) fn campaign_form(
    root: &mut SplatRoot,
    locked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let focus = std::mem::take(&mut root.app.campaigns.focus_name);
    let c = &root.app.campaigns;
    let (name, path) = c.form_words();
    // A folder that holds a campaign gives the name, so the keyboard goes to the next field.
    let named = c.existing_name().is_some();
    let action = c.add_action();
    let remote = c.import_id().map(str::to_owned);
    let form_owner = remote.clone().unwrap_or_else(|| "add".into());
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
    let title = TextField::new("campaign_name-add", name.to_owned())
        .name("Campaign name")
        .on_change(kit::on_edit(cx, |r, w: &str| {
            r.app.campaigns.set_form_name(w)
        }));
    let title = match c.named_by_folder() {
        true => title.focus_selected(focus && !named),
        false => title.focus(focus && !named),
    };
    let title = match c.existing_name() {
        Some(saved) => TextField::new("campaign_saved_name-add", saved.to_owned())
            .name("Saved campaign name")
            .disabled(true),
        None => title.on_enter(kit::on_act(cx, enter.clone())),
    };
    let field = TextField::new("campaign_folder-add", path.to_owned())
        .name("Folder")
        .focus(focus && named)
        .on_change(kit::on_edit(cx, |r, w: &str| {
            r.app.campaigns.set_form_path(w)
        }))
        .on_enter(kit::on_act(cx, enter))
        .on_blur(kit::on_act(cx, |r| r.app.campaigns.inspect_folder(&r.ctx)));
    let reason = locked.or(c.form_reason_words());
    let form = if !c.all().is_empty() || c.import_open() {
        let leave = kit::on_act(cx, |root| root.app.campaigns.leave_form());
        kit::pane_step::form(Default::default(), leave)
    } else {
        kit::v_flex()
    }
    .id(ElementId::Name(
        format!("campaign-form-{form_owner}").into(),
    ))
    .w_full()
    .max_w(FORM_WIDTH)
    .pt(XS);
    let primary = reason.is_none()
        && !(root.app.page == crate::Page::Settings && root.app.settings.connect_ready());
    let create = Button::primary_when(primary, "campaign-add", action.label())
        .blocked(reason)
        .on_click(kit::on_edit(cx, click));
    // The form of the first campaign has no other state to go back to.
    let first = c.all().is_empty() && !c.import_open();
    let typed = !c.import_open() && c.form_words() != ("", "");
    let exit = if typed { "Discard" } else { "Cancel" };
    let exit = (!first).then(|| {
        Button::quiet("campaign-add-cancel", exit).on_click(kit::clicked(cx, |root| {
            root.app.campaigns.cancel_form();
            root.app.campaigns.form_open = false;
        }))
    });
    let actions = match exit {
        Some(exit) => kit::button::form_actions(exit, create),
        None => kit::button::line([create]),
    };
    let words = reason.map(str::to_owned).or(c.folder_words());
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
    let actions = column.child(words).child(actions);
    let browse = kit::clicked(cx, |r| {
        if r.app.campaigns.browse_folder() {
            r.app.campaigns.inspect_folder(&r.ctx);
        }
    });
    let folder = field.with_browse("campaign-browse-add", |b| {
        b.density(Density::Read).on_click(browse)
    });
    let title = title.field("Campaign name", c.name_in_use().map(Into::into), None);
    let mut form = form.child(title.pb(S));
    // The start page has `Open an existing folder` under the form, so its folder waits for a name.
    let starts = first && root.app.page != crate::Page::Settings;
    if !(starts && c.form_untouched()) {
        form = form
            .child(kit::field("Folder", None, None, folder).pb(XS))
            .child(kit::help(crate::campaigns::FOLDER_HELP));
    }
    let mut form = form.child(actions);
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
    if !root.pages.save.on_page() {
        return None;
    }
    match root.app.page {
        crate::Page::Campaign if root.app.campaign_tab() == crate::CampaignTab::Link => {
            let forms = crate::CombatFolder::ALL.map(CombatFolder);
            let forms = [SessionFolder].into_iter().chain(forms);
            root.pages
                .save
                .owner(forms.map(|form| (form, form.unsaved(&root.app))))
        }
        _ => None,
    }
}

fn submit(root: &mut SplatRoot, action: AddAction, remote: Option<&str>) {
    let app = &mut root.app;
    if app.campaigns.import_id() != remote || app.campaigns.add_action() != action {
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
    if root.app.campaigns.form_reason_words().is_some() || root.leave_for_list().is_err() {
        return;
    }
    let (open, makes) = {
        let campaigns = &root.app.campaigns;
        (campaigns.active_id(), campaigns.add_action())
    };
    let linked = root.app.campaigns.commit_form();
    // A new campaign starts with the steps on its DM screen.
    if makes == AddAction::Add && root.app.campaigns.active_id() != open {
        root.app.page = crate::Page::Screen;
    }
    if let Some(before) = linked {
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
