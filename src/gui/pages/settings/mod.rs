pub(crate) mod account;
mod archives;
pub(crate) mod campaign_list;
mod recording;
#[cfg(test)]
mod tests;
use crate::gui::SplatRoot;
use crate::gui::kit;
use crate::gui::theme::L;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
#[derive(Default)]
pub struct State {
    archives: Option<archives::Cleanup>,
    scan: Option<archives::Scan>,
    account_question: Option<account::Question>,
    account_open: bool,
    pub(crate) cookie_help_open: bool,
    touchpad_open: bool,
    pub(crate) focus_name: bool,
    pub(crate) import_open: Option<bool>,
    pub(crate) scroll: gpui::ScrollHandle,
    pub(crate) reveal: Option<Reveal>,
    pub(crate) recording: recording::State,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reveal {
    Import,
    Connect,
    CampaignResults,
    Touchpad,
    Instructions,
    SavedKeys,
}

pub(crate) fn open_connect(root: &mut SplatRoot) {
    root.pages.settings.account_open = true;
    root.pages.settings.reveal = Some(Reveal::Connect);
}

pub(crate) fn revealed(root: &mut SplatRoot, which: Reveal, element: AnyElement) -> AnyElement {
    if root.pages.settings.reveal != Some(which) {
        return element;
    }
    root.pages.settings.reveal = None;
    kit::reveal::revealed(element, Some(kit::reveal::Align::Least))
}

pub(crate) fn save_key(root: &mut SplatRoot) {
    match root.app.settings_tab {
        crate::SettingsTab::Account => {
            campaign_list::save_details_key(root);
        }
        crate::SettingsTab::Recording => recording::save(root),
    }
}

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.page != crate::Page::Settings
        || root.app.settings_tab != crate::SettingsTab::Recording
    {
        root.pages.settings.recording.shown = false;
        root.app.processing.clear_focus();
    }
    root.app.campaigns.poll_folder();
    archives::poll(root, kit::menu::any_open(window, cx));
}

fn start_session(root: &SplatRoot) -> bool {
    let sessions = &root.app.sessions;
    !sessions.folder_missing()
        && !sessions.gv_locked()
        && sessions.gv_notes().is_empty()
        && !sessions.gv_form_open()
}

fn session_action(root: &SplatRoot) -> &'static str {
    let sessions = &root.app.sessions;
    if sessions.folder_missing() || sessions.gv_locked() {
        "Open Session"
    } else if start_session(root) {
        "New session"
    } else {
        "Continue session"
    }
}

pub(crate) fn footer(
    root: &SplatRoot,
    scope: &kit::UndoScope,
    list: bool,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let c = &root.app.campaigns;
    let mut lines = vec![];
    if list || c.editing_active() {
        if let Some(id) = c.editing() {
            lines.extend(kit::acts(
                "details",
                scope,
                c.details.of(id),
                cx,
                |r| &mut r.app.campaigns,
                |c| &mut c.details,
            ));
        }
        lines.extend(campaign_list::form_error_inline(root, cx));
    } else if let Some(error) = c.active_id().and_then(|id| c.manifest_error(id)) {
        lines.push(kit::Message::new(kit::Tone::Error, error.to_owned()).into_any_element());
    }
    if let Some(error) = c.switch_error().or(root.app.dndbeyond.error.as_deref()) {
        lines.push(kit::Message::new(kit::Tone::Error, error.to_owned()).into_any_element());
    }
    if list {
        lines.extend(kit::acts::guarded(
            "campaigns",
            scope,
            c.acts.newest_first(),
            cx,
            |r| &mut r.app.campaigns,
            |c| &mut c.acts,
            kit::acts::Guard {
                blocked: campaign_list::list_lock(root),
                allow: |r| campaign_list::list_lock(r).is_none() && r.can_leave_campaign(),
            },
        ));
        if let Some(owner) = c.opened_after_removal
            && c.acts.of(owner).is_some()
            && let Some(name) = c.active_id().and_then(|id| c.campaign_label(id))
        {
            lines.push(kit::secondary_text(format!("Opened “{name}”.")).into_any_element());
        }
        if let Some((id, words)) = &c.added
            && c.active_id() == Some(*id)
        {
            let id = *id;
            let session = kit::Button::primary_when(
                c.all().len() == 1 && !c.form_open(),
                "campaign-session",
                session_action(root),
            )
            .on_click(cx.listener(move |r, _, _, cx| {
                if !r.app.campaigns.follow_added(id) {
                    return;
                }
                r.app.sessions.gv_show_notes();
                if start_session(r) {
                    super::sessions::new_item(r);
                }
                r.show_page(crate::Page::Sessions, cx);
            }));
            let build = kit::Button::secondary("campaign-build", "Build an encounter").on_click(
                kit::clicked(cx, move |r| {
                    if r.app.campaigns.follow_added(id) {
                        r.app
                            .encounters
                            .asks
                            .push(crate::requests::Ask::NewEncounter);
                    }
                }),
            );
            lines.push(
                kit::Message::new(
                    kit::Tone::Info,
                    if words.is_empty() {
                        "Current campaign."
                    } else {
                        words.as_str()
                    }
                    .to_owned(),
                )
                .action(session)
                .action(build)
                .into_any_element(),
            );
        }
    } else {
        lines.extend(kit::acts(
            "campaign-link",
            scope,
            c.active_id().and_then(|id| c.links.of(id)),
            cx,
            |r| &mut r.app.campaigns,
            |c| &mut c.links,
        ));
    }
    lines
}

pub(crate) fn render_account(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let blocked = root.app.blocked_switch();
    let (_, session) = root.app.settings.campaign_session();
    let dialog = archives::dialog(root, window, cx).or_else(|| account::dialog(root, window, cx));
    let layout = kit::FormLayout::new(root.page_width(window, cx)).settings(
        "settings-campaigns",
        "settings-account",
        "settings-narrow",
        &root.pages.settings.scroll,
    );
    let list = campaign_list::list(root, session, blocked, !layout.split(), window, cx);
    let account = account::render(root, layout.split(), window, cx);
    let (campaign_scope, _) = layout.scopes();
    let results = footer(root, campaign_scope, true, cx);
    let results = revealed(
        root,
        Reveal::CampaignResults,
        kit::v_flex()
            .w_full()
            .pl(crate::gui::theme::S)
            .children(results)
            .into_any_element(),
    );
    let campaigns = kit::v_flex().child(list).child(results);
    let account = kit::v_flex()
        .child(account)
        .children(
            root.app
                .settings
                .error()
                .map(|e| kit::Message::new(kit::Tone::Error, e.to_owned())),
        )
        .child(about(root, cx));
    let body = layout.draw(campaigns, account);
    root.pages.settings.reveal = None;
    div()
        .size_full()
        .child(body)
        .children(dialog)
        .into_any_element()
}

pub(crate) fn preferences(cx: &Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("settings-preferences", "App preferences")
        .hint("Touchpad scrolling speed and sample")
        .on_click(kit::clicked(cx, |root| {
            root.app.settings_tab = crate::SettingsTab::Account;
            root.pages.settings.touchpad_open = true;
            root.pages.settings.reveal = Some(Reveal::Touchpad);
        }))
}

fn about(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let open = root.pages.settings.touchpad_open;
    let mut touchpad = kit::Section::new("settings-touchpad", "Touchpad", open).on_toggle(
        kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.touchpad_open = *open;
            root.pages.settings.reveal = open.then_some(Reveal::Touchpad);
        }),
    );
    if open {
        touchpad = touchpad.child(root.touchpad_control(cx));
    }
    let touchpad = revealed(root, Reveal::Touchpad, touchpad.into_any_element());
    kit::v_flex()
        .pl(crate::gui::theme::S)
        .pt(L)
        .gap(crate::gui::theme::XS)
        .child(kit::group_heading("About Splat", 0, true))
        .child(kit::body_text(format!(
            "Splat {}",
            crate::commands::VERSION
        )))
        .child(
            kit::button::toolbar(
                kit::Button::quiet("settings-keys", "Keys")
                    .density(crate::gui::theme::Density::Read)
                    .key("F1")
                    .hint("The keys of each page and of every page")
                    .on_click(cx.listener(|root, _, window, cx| {
                        crate::gui::keys::toggle(root, window, cx);
                    })),
            )
            .flex_wrap()
            .items_start()
            .gap(L)
            .child(crate::gui::keys::report_section(
                root,
                "settings-report-problem",
                cx,
            )),
        )
        .child(touchpad)
        .into_any_element()
}
pub(crate) use recording::render as render_recording;

pub(crate) fn render_add_campaign_form(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.campaigns.import_open() {
        root.app.campaigns.focus_add();
    }
    root.app.campaigns.set_form_open(true);
    let locked = root.app.campaigns.list_lock(root.app.blocked_switch());
    let form = campaign_list::campaign_form(root, locked, cx);
    let error = campaign_list::form_error_inline(root, cx);
    kit::v_flex()
        .w_full()
        .pl(crate::gui::theme::S)
        .child(form)
        .children(error)
        .into_any_element()
}
