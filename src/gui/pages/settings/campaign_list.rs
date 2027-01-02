use crate::SettingsForm::{self, CombatFolder, SessionFolder};
use crate::auth::Session;
use crate::campaigns::{AddAction, Campaigns};
use crate::content_workspace::CampaignReadError;
use crate::gui::kit::{
    self, Button, MenuButton, MenuItem, Message, Section, Status, TextField, Tone,
};
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::persistence::Campaign;
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement, IntoElement, MouseDownEvent,
    ParentElement, SharedString, Styled, Window,
};
use uuid::Uuid;

pub(crate) fn id(prefix: &str, uuid: Uuid) -> ElementId {
    ElementId::Name(SharedString::from(format!("{prefix}-{uuid}")))
}

/// The destination of a restore, including the case where a plain note took that name.
pub(crate) enum RestorePath {
    Held(String),
    New,
    Occupied(String),
}

impl RestorePath {
    pub(crate) fn of(campaigns: &Campaigns, id: Uuid) -> Self {
        if let Some(path) = campaigns.occupied_restore_path(id) {
            Self::Occupied(path.to_owned())
        } else {
            campaigns.held_path(id).map_or(Self::New, Self::Held)
        }
    }
}

/// A reader without the last good copy reports the default path. Keep every other
/// diagnostic, including errors in other notes and the folder prefix from Settings.
pub(crate) fn file_error(campaigns: &Campaigns, id: Uuid, words: &str) -> String {
    let prefix = [CampaignReadError::Absent, CampaignReadError::Occupied]
        .into_iter()
        .find_map(|error| words.strip_suffix(error.message()));
    let Some(prefix) = prefix.filter(|_| campaigns.confirmed_missing(id)) else {
        return words.to_owned();
    };
    let name = match RestorePath::of(campaigns, id) {
        RestorePath::Held(path) => path,
        RestorePath::New => "The campaign file".to_owned(),
        RestorePath::Occupied(path) => {
            let advice = crate::content_workspace::occupied_campaign_path(&path);
            return format!("{prefix}{advice}");
        }
    };
    format!("{prefix}{name} is missing. Open Campaign → Packages to restore the campaign file.")
}

/// The row and Link and folder give the same advice and offer the same actions.
pub(crate) enum FolderState {
    Available,
    Checking,
    Repair,
    Missing(&'static str),
    MissingFile(RestorePath),
}

impl FolderState {
    pub(crate) fn of(root: &SplatRoot, campaign: &Campaign) -> Self {
        let path = &campaign.path;
        let campaigns = &root.app.campaigns;
        if !path.is_dir() {
            return if matches!(path.try_exists(), Ok(false)) {
                Self::Missing("Folder missing")
            } else {
                Self::Missing("Folder unavailable")
            };
        }
        if campaigns.manifest_missing(campaign) {
            if campaigns.checking_name(campaign.id) && !campaigns.confirmed_missing(campaign.id) {
                Self::Checking
            } else {
                Self::MissingFile(RestorePath::of(campaigns, campaign.id))
            }
        } else if campaigns.needs_file_check(campaign.id) {
            Self::Repair
        } else {
            Self::Available
        }
    }

    pub(crate) fn status(&self) -> Status {
        let c = colors();
        let warning = |words: SharedString| Status::new(icons::WARN, words, c.result.warning);
        match self {
            Self::Available => Status::new(icons::OK, "Folder available", c.result.success),
            Self::Checking => Status::new(icons::BUSY, "Checking folder…", c.connection.busy),
            Self::Repair => warning("Check campaign file".into()),
            Self::Missing(why) => warning((*why).into()),
            Self::MissingFile(RestorePath::Held(path)) => warning(format!("{path} missing").into()),
            Self::MissingFile(RestorePath::New) => warning("Campaign file missing".into()),
            Self::MissingFile(RestorePath::Occupied(path)) => {
                warning(format!("Another note uses {path}").into())
            }
        }
    }

    pub(crate) fn can_choose(&self) -> bool {
        matches!(self, Self::Missing(_) | Self::MissingFile(_))
    }

    pub(crate) fn rename_lock(&self, root: &SplatRoot) -> Option<SharedString> {
        if let Some(lock) = name_lock(root) {
            return Some(lock.into());
        }
        Some(match self {
            Self::Available => return None,
            Self::Checking => "Wait for the folder check to finish.".into(),
            Self::Repair => "Check the campaign file before renaming.".into(),
            Self::Missing(_) => "Choose the new folder or restore the campaign folder first.".into(),
            Self::MissingFile(RestorePath::Held(path)) => {
                format!("Choose the new folder or restore {path} first.").into()
            }
            Self::MissingFile(RestorePath::New) => {
                "Choose the new folder or restore the campaign file first.".into()
            }
            Self::MissingFile(RestorePath::Occupied(path)) => format!(
                "Choose the new folder or move the note at {path} before restoring the campaign file."
            ).into(),
        })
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
    if importing && root.app.campaigns.focus_name {
        root.pages.settings.import_open = Some(true);
        root.pages.settings.reveal = Some(super::Reveal::Import);
    }
    let import_open = root.pages.settings.import_open.unwrap_or(all.is_empty());
    let import_visible = session.is_some() && import_open && importing;
    let show_add = !import_visible;
    column = column.child(kit::gap(S));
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
    let folder = FolderState::of(root, campaign);
    // For a repair the error below already names the file and the next step.
    let problem = (matches!(folder, FolderState::Checking) || folder.can_choose()).then(|| {
        let choose = folder
            .can_choose()
            .then(|| folder_button(root, campaign_id, cx));
        kit::wrapping_row()
            .gap_x(S)
            .child(kit::status(&folder.status()))
            .children(choose)
    });
    let error = campaigns
        .manifest_error(campaign_id)
        .map(|words| file_error(campaigns, campaign_id, words));
    let block = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(title)
        .child(kit::text::path_line(
            Type::Small,
            c.muted,
            campaign.path.display().to_string(),
        ))
        .children(problem)
        .children(folder_refusal(root, campaign))
        .children(error.map(|error| kit::text(Type::Small, c.result.error, error)));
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
    let ddb = &root.app.dndbeyond;
    let (icon, color, link) = match ddb.link_label(campaigns, campaign) {
        None if !campaigns.link_known(campaign.id) => {
            (icons::WARN, c.result.warning, "Link unknown".into())
        }
        None => (icons::SYNC_OFF, c.muted, "Not linked".into()),
        Some(name) if ddb.missing_link(campaign) => (icons::WARN, c.result.warning, name),
        Some(name) => (icons::LINK, c.muted, format!("Linked to {name}")),
    };
    let linked = kit::h_flex()
        .flex_1()
        .min_w_0()
        .gap(XS)
        .child(kit::icon(icon, Type::Small, color))
        .child(kit::text::one_line(Type::Small, color, link).min_w_0());
    let mut status = kit::h_flex()
        .h(Density::Read.control())
        .gap(S)
        .child(linked);
    let more = kit::IconButton::more(id("campaign-more", campaign_id), label);
    let popup = id("campaign-menu", campaign_id);
    let named = campaign.clone();
    let rename = MenuItem::new("Rename…").blocked(folder.rename_lock(root));
    let rename = rename.on_click(kit::clicked(cx, move |r| start_rename(r, &named)));
    let mut menu = MenuButton::new(popup.clone(), more).item(rename);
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
    section.into_any_element()
}

/// The name of a campaign in a field, until the DM presses Enter or another place.
pub(crate) struct Rename {
    campaign: Uuid,
    /// The name when the DM started. Another program can change it.
    from: String,
    name: String,
    focus: bool,
    save: RenameSave,
}

enum RenameSave {
    Editing,
    Refused(String),
    /// Only Enter can replace the outside name that the warning identified.
    Confirm(String),
}

/// Make the name a field, with its words selected.
pub(crate) fn start_rename(root: &mut SplatRoot, campaign: &Campaign) {
    root.pages.settings.rename = Some(Rename {
        campaign: campaign.id,
        from: campaign.name.clone(),
        name: campaign.name.clone(),
        focus: true,
        save: RenameSave::Editing,
    });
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
    let warning = match &form.save {
        RenameSave::Editing => same(),
        RenameSave::Refused(why) | RenameSave::Confirm(why) => Some(why.clone()),
    };
    let confirm = matches!(form.save, RenameSave::Confirm(_));
    let end = |save: bool| {
        kit::on_window_act(cx, move |root, window, cx| {
            if save {
                save_name(root, owner, true);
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
                if matches!(form.save, RenameSave::Refused(_)) {
                    form.save = RenameSave::Editing;
                }
            }
        }))
        .on_enter(end(true))
        .on_escape(end(false))
        .on_blur(kit::on_window_act(cx, move |root, window, cx| {
            if window.is_window_active() {
                save_name(root, owner, false);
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
        .children(
            confirm.then(|| kit::help("Press Enter to replace that name or Escape to keep it.")),
        )
        .into_any_element()
}

/// Save the name in the field. A refused name stays there with the reason. A press outside an empty
/// field keeps the old name.
fn save_name(root: &mut SplatRoot, owner: Uuid, enter: bool) {
    let take = |form: &mut Rename| {
        form.campaign == owner && (enter || matches!(form.save, RenameSave::Editing))
    };
    let Some(mut form) = root.pages.settings.rename.take_if(take) else {
        return;
    };
    let name = form.name.trim();
    if name == form.from || name.is_empty() && !enter {
        return;
    }
    let locked = name_lock(root);
    let campaigns = &mut root.app.campaigns;
    let saved = locked.map_or_else(
        || campaigns.rename(owner, &form.from, name),
        |why| Err(why.to_owned()),
    );
    if let Err(why) = saved {
        form.save = if locked.is_none()
            && !name.is_empty()
            && let Some(now) = campaigns.campaign(owner)
            && now.name != form.from
        {
            form.from.clone_from(&now.name);
            RenameSave::Confirm(why)
        } else if matches!(form.save, RenameSave::Confirm(_)) {
            RenameSave::Confirm(format!("{why} The saved name is “{}”.", form.from))
        } else {
            RenameSave::Refused(why)
        };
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
        .on_click(kit::clicked(cx, move |root| {
            find_folder(root, owner);
        }))
}

/// True when this choice failed. Cancelling makes no new choice.
pub(crate) fn find_folder(root: &mut SplatRoot, owner: Uuid) -> bool {
    let Some(folder) = crate::hermetic::pick_folder(None) else {
        return false;
    };
    let left = root.leave_for_list().map_err(str::to_owned);
    let follow = |()| root.app.campaigns.follow_folder(owner, &folder);
    let why = left.and_then(follow).err();
    root.app.campaigns.refused_folder = why.map(|why| (owner, folder, why));
    root.app.campaigns.refused_folder.is_some()
}

/// Why Splat did not take the folder that the DM chose, while the campaign has none.
pub(crate) fn folder_refusal(root: &SplatRoot, campaign: &Campaign) -> Option<Message> {
    let (owner, path, why) = root.app.campaigns.refused_folder.as_ref()?;
    let shows = *owner == campaign.id && FolderState::of(root, campaign).can_choose();
    shows.then(|| {
        Message::new(Tone::Warning, why.clone())
            .small()
            .detail(kit::text::path_line(
                Type::Small,
                colors().muted,
                path.display().to_string(),
            ))
            .detail(kit::secondary_text(
                "Choose the folder with this campaign’s file, usually Campaign.md.",
            ))
    })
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
    let exit = if c.form_edited() { "Discard" } else { "Cancel" };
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
    let forms = crate::CombatFolder::ALL.map(CombatFolder);
    let forms = [SessionFolder].into_iter().chain(forms);
    let forms = forms.map(|form| (form, form.unsaved(&root.app)));
    root.pages.save.owner(forms)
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
    if linked {
        root.app
            .open_tab(crate::PageTab::Campaign(crate::CampaignTab::Link));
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

/// A folded list has room for one reminder. The rows identify each draft.
pub(crate) fn held_import(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<kit::StatusLink> {
    let campaigns = &root.app.campaigns;
    if root
        .pages
        .settings
        .import_open
        .unwrap_or(campaigns.all().is_empty())
        || root.app.settings.campaign_session().1.is_none()
    {
        return None;
    }
    let drafts = root
        .app
        .dndbeyond
        .remotes
        .iter()
        .filter_map(|remote| {
            let name = campaigns.held_import(&remote.id)?;
            campaigns
                .linked_campaign(&remote.id)
                .is_none()
                .then_some((remote, name))
        })
        .collect::<Vec<_>>();
    let (remote, name) = *drafts.first()?;
    let (kind, title) = match drafts.len() {
        1 => (
            "import",
            if name.trim().is_empty() {
                remote.name.clone()
            } else {
                name.to_owned()
            },
        ),
        count => ("imports", format!("({count})")),
    };
    let id = remote.id.clone();
    let show = kit::clicked(cx, move |root| {
        root.pages.settings.import_open = Some(true);
        resume_import(root, &id);
    });
    Some(kit::pane_step::held_form(
        "campaign-import-held",
        kind,
        &title,
        show,
    ))
}

fn resume_import(root: &mut SplatRoot, id: &str) {
    let app = &mut root.app;
    if let Some(remote) = app.dndbeyond.remote(id) {
        app.campaigns.begin_import(id, &remote.name);
    }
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
            if !*open && root.app.campaigns.import_open() {
                root.app.campaigns.leave_form();
            }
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
    if ddb.refresh_error().is_some() {
        let words = if ddb.remotes.is_empty() {
            "Refresh failed"
        } else {
            "Refresh failed. Showing the last list."
        };
        section = section.child(kit::status(&Status::new(
            icons::WARN,
            words,
            c.result.warning,
        )));
    }
    if ddb.listed() && ddb.remotes.is_empty() {
        section = section.child(kit::body_text("This account has no campaigns."));
    }
    let campaigns = &root.app.campaigns;
    let labeled = ddb
        .remotes
        .iter()
        .map(|r| (r.clone(), ddb.label(r, campaigns)));
    let remotes: Vec<_> = labeled.collect();
    let widths = remotes
        .iter()
        .map(|(_, name)| f32::from(kit::measure::exact_width(window, Type::Strong, name)));
    let column = widths.fold(0.0, f32::max);
    let unlinked = campaigns.active_campaign();
    let unlinked = unlinked.filter(|campaign| {
        campaigns.link_known(campaign.id) && campaign.dndbeyond_campaign_id.is_none()
    });
    let unlinked = unlinked.and_then(|campaign| campaigns.campaign_label(campaign.id));
    for (at, (remote, name)) in remotes.into_iter().enumerate() {
        let campaigns = &root.app.campaigns;
        let importing = campaigns.import_id() == Some(&remote.id);
        let linked = campaigns.linked_campaign(&remote.id).map(|c| c.id);
        let title = kit::text::one_line(Type::Strong, c.text, name.clone());
        let held = campaigns
            .held_import(&remote.id)
            .filter(|_| linked.is_none());
        let draft = held.map(|title| {
            let words = format!("Unsaved {title}").trim().to_owned();
            kit::text(Type::Small, c.document.unsaved, words)
        });
        let mut row = kit::h_flex().gap(L).min_h(Density::Read.control()).child(
            kit::v_flex()
                .w(gpui::px(column))
                .flex_shrink_1()
                .min_w_0()
                .child(title)
                .children(draft),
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
            let verb = if held.is_some() { "Resume" } else { "Add" };
            let button = Button::quiet(("ddb-add", at), format!("{verb}…"))
                .name(format!("{verb} {name} from D&D Beyond"))
                .blocked(lock);
            row = row.child(button.on_click(kit::clicked(cx, move |r| {
                resume_import(r, &remote.id);
            })));
        }
        section = section.child(row);
        if importing {
            let form = campaign_form(root, lock, cx);
            section = section.child(super::revealed(
                &mut root.pages.settings.reveal,
                super::Reveal::Import,
                form,
            ));
        }
    }
    section.into_any_element()
}

fn show_link(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    // This act names its page, so the campaign does not open where the DM left it.
    root.app.campaigns.opened = false;
    root.app.set_campaign_tab(crate::CampaignTab::Link);
    root.show_page(crate::Page::Campaign, cx);
}
