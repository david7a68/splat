pub(crate) mod account;
mod archives;
pub(crate) mod campaign_list;
mod recording;
#[cfg(test)]
mod tests;
use crate::gui::SplatRoot;
use crate::gui::kit;
use crate::gui::theme::{Density, FORM_WIDTH, L, READER_MEASURE, S, SCROLL_BAR_WIDTH, XL, XS};
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};
#[derive(Default)]
pub struct State {
    archives: Option<archives::Cleanup>,
    scan: Option<archives::Scan>,
    account_question: Option<account::Question>,

    pub(crate) cookie_help_open: bool,
    reload: Option<Reload>,

    pub(crate) import_open: Option<bool>,
    pub(crate) scroll: gpui::ScrollHandle,
    pub(crate) reveal: Option<Reveal>,
    pub(crate) recording: recording::State,
}
/// The DM asked for Reload from disk. The words for it are made at each draw.
struct Reload {
    campaign: Option<uuid::Uuid>,
    /// Something held the open campaign, so Splat did not read the list of campaigns.
    list_held: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reveal {
    Import,
    Connect,
    CampaignResults,
    Instructions,
    SavedKeys,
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
            if campaign_list::campaign_save(root).is_some() {
                campaign_list::commit(root);
            }
        }
        crate::SettingsTab::Recording => recording::save(root),
    }
}

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let tab = (root.app.page == crate::Page::Settings).then_some(root.app.settings_tab);
    if tab != Some(crate::SettingsTab::Recording) {
        root.pages.settings.recording.shown = false;
        root.app.processing.clear_focus();
    }
    let open = root.app.campaigns.active_id();
    let here = tab == Some(crate::SettingsTab::Account);
    let asked = &mut root.pages.settings.reload;
    asked.take_if(|asked| !here || asked.campaign != open);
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

pub(crate) fn footer(root: &SplatRoot, list: bool, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let c = &root.app.campaigns;
    let mut lines = vec![];
    if list || c.editing_active() {
        if let Some(id) = c.editing() {
            lines.extend(kit::acts(
                "details",
                c.forms.shown(|owner| owner == id.to_string()),
                cx,
                |r| &mut r.app.campaigns,
                |c| &mut c.forms,
            ));
        }
        lines.extend(campaign_list::form_error_inline(root, cx));
    } else if let Some(error) = c.active_id().and_then(|id| c.manifest_error(id)) {
        lines.push(kit::Message::new(kit::Tone::Error, error.to_owned()).into_any_element());
    }
    if let Some(error) = (c.switch_error.as_deref()).or(root.app.dndbeyond.error.as_deref()) {
        lines.push(kit::Message::new(kit::Tone::Error, error.to_owned()).into_any_element());
    }
    if list {
        lines.extend(kit::acts::guarded(
            "campaigns",
            c.acts.newest_first(),
            cx,
            |r| &mut r.app.campaigns,
            |c| &mut c.acts,
            kit::acts::Guard {
                blocked: campaign_list::list_lock(root),
                allow: |r| campaign_list::list_lock(r).is_none() && r.can_leave_campaign(),
            },
        ));
        if let Some(name) = c.added.and_then(|id| c.campaign_label(id)) {
            let session = kit::Button::primary_when(
                c.all().len() == 1 && !c.form_open,
                "campaign-session",
                session_action(root),
            )
            .on_click(cx.listener(move |r, _, _, cx| {
                r.app.sessions.gv_show_notes();
                if start_session(r) {
                    super::sessions::new_item(r);
                }
                r.show_page(crate::Page::Sessions, cx);
            }));
            let build = kit::Button::secondary("campaign-build", "Build an encounter").on_click(
                kit::clicked(cx, |r| {
                    r.app
                        .encounters
                        .asks
                        .push(crate::requests::Ask::NewEncounter);
                }),
            );
            let open = kit::Message::new(kit::Tone::Info, format!("“{name}” is open."));
            lines.push(open.action(session).action(build).into_any_element());
        }
    } else {
        lines.extend(kit::acts(
            "campaign-link",
            c.links
                .shown(|owner| c.active_id().is_some_and(|id| owner == id.to_string())),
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
    let (_, session) = root.app.settings.campaign_session();
    let dialog = archives::dialog(root, window, cx).or_else(|| account::dialog(root, window, cx));
    let split = root.page_width(window, cx) >= (READER_MEASURE + SCROLL_BAR_WIDTH) * 2. + XL;
    let list = campaign_list::list(root, session, window, cx);
    let account = account::render(root, split, window, cx);
    let results = footer(root, true, cx);
    let results = revealed(
        root,
        Reveal::CampaignResults,
        kit::v_flex()
            .w_full()
            .pl(S)
            .children(results)
            .into_any_element(),
    );
    let campaigns = kit::v_flex().child(list).child(results);
    let account = kit::v_flex()
        .child(account)
        .child(this_computer(root, cx))
        .child(about(root, cx));
    let pane = kit::Pane::form("settings-campaigns").scroll(&root.pages.settings.scroll);
    let body = if split {
        let half = || div().flex_1().min_w_0().h_full();
        let side = kit::Pane::form("settings-account").child(account);
        kit::flex_row()
            .size_full()
            .pt(L)
            .gap(XL)
            .child(
                half()
                    .max_w(FORM_WIDTH + SCROLL_BAR_WIDTH)
                    .child(pane.child(campaigns)),
            )
            .child(half().child(side))
    } else {
        let column = kit::v_flex().w_full().max_w(FORM_WIDTH).pt(L);
        div()
            .size_full()
            .child(pane.child(column.child(campaigns).child(account)))
    };
    root.pages.settings.reveal = None;
    div()
        .size_full()
        .child(body)
        .children(dialog)
        .into_any_element()
}

/// The drafts on the pages go to their file first: they can hold the campaign.
pub(crate) fn reload_key(root: &mut SplatRoot) {
    root.can_leave_campaign();
    reload(root);
}

fn reload(root: &mut SplatRoot) {
    let list_held = root.app.reload_from_disk();
    archives::rescan(root);
    root.pages.settings.reload = Some(Reload {
        campaign: root.app.campaigns.active_id(),
        list_held,
    });
}

/// The line under Reload from disk. A file that Splat cannot read is named at its own place.
fn reload_words(root: &SplatRoot) -> String {
    let app = &root.app;
    let Some(asked) = &root.pages.settings.reload else {
        return "Splat reads changed files again when you come back to its window. \
                Use this if a change does not show."
            .into();
    };
    if app.lookup.updating_index() {
        return "Reading the files…".into();
    }
    if let Some(fault) = &app.lookup.error {
        return fault.clone();
    }
    match asked.list_held {
        false => "Splat read the files again.".into(),
        true => list_not_read(app),
    }
}

fn list_not_read(app: &crate::SplatApp) -> String {
    const NOT_READ: &str = "Splat did not read the list of campaigns.";
    match app.blocked_switch() {
        Some(why) => format!("{NOT_READ} {why} Then reload again."),
        None => format!("{NOT_READ} Reload again."),
    }
}

/// What F5 says. Settings has its own line for that.
pub(crate) fn reload_notice(root: &SplatRoot) -> Option<String> {
    let asked = root.pages.settings.reload.as_ref()?;
    let elsewhere = root.app.page != crate::Page::Settings;
    elsewhere.then(|| match asked.list_held {
        false => "Splat reads the files again.".into(),
        true => list_not_read(&root.app),
    })
}

/// What holds on this computer, for every campaign.
fn this_computer(root: &SplatRoot, cx: &Context<SplatRoot>) -> Div {
    let reload = kit::Button::secondary("settings-reload", "Reload from disk")
        .density(Density::Read)
        .icon(crate::gui::icons::REFRESH)
        .hint("Reload from disk (F5)")
        .on_click(kit::clicked(cx, reload_key));
    let words = reload_words(root);
    let status = kit::help(words.clone()).id("settings-reload-status");
    kit::v_flex()
        .pl(S)
        .pt(L)
        .gap(S)
        .child(kit::group_heading("This computer", 0, true))
        .child(root.touchpad_control(cx))
        .child(kit::gap(S))
        .child(kit::button::line([reload]))
        .child(kit::named_target(status, gpui::Role::Status, words))
}

fn about(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::v_flex()
        .pl(S)
        .pt(L)
        .gap(XS)
        .child(kit::group_heading("About Splat", 0, true))
        .child(kit::body_text(format!(
            "Splat {}",
            crate::commands::VERSION
        )))
        .child(
            kit::button::toolbar(
                kit::Button::quiet("settings-keys", "Keys")
                    .density(Density::Read)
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
    root.app.campaigns.form_open = true;
    let form = campaign_list::campaign_form(root, campaign_list::list_lock(root), cx);
    let error = campaign_list::form_error_inline(root, cx);
    kit::v_flex()
        .w_full()
        .pl(S)
        .child(form)
        .children(error)
        .into_any_element()
}
