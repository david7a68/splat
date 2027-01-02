mod archives;
pub(crate) mod campaign_list;
#[cfg(test)]
mod tests;
use crate::gui::SplatRoot;
use crate::gui::kit;
use crate::gui::theme::{Density, FORM_WIDTH, L, READER_MEASURE, S, SCROLL_BAR_WIDTH, XL, XS};
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder,
};
pub(crate) use splat_settings_view::Reveal;
use splat_settings_view::{Host, Page, account, recording, revealed};
#[derive(Default)]
pub struct State {
    archives: Option<archives::Cleanup>,
    scan: Option<archives::Scan>,
    account: account::State,
    reload: Option<Reload>,

    rename: Option<campaign_list::Rename>,
    /// What the button of the campaign form said when the mouse went down on it.
    pressed: Option<crate::campaigns::AddAction>,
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

fn page(root: &mut SplatRoot) -> Page<'_> {
    let state = &mut root.pages.settings;
    Page {
        account: &mut state.account,
        recording: &mut state.recording,
        reveal: &mut state.reveal,
        settings: &mut root.app.settings,
        processing: &mut root.app.processing,
        ctx: &root.ctx,
    }
}

pub(crate) fn save_key(root: &mut SplatRoot) {
    match root.app.settings_tab {
        crate::SettingsTab::Account => {}
        crate::SettingsTab::Recording => recording::save(&mut page(root)),
    }
}

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let tab = (root.app.page == crate::Page::Settings).then_some(root.app.settings_tab);
    if tab != Some(crate::SettingsTab::Recording) {
        root.pages.settings.recording.hide();
        root.app.processing.clear_focus();
    }
    let open = root.app.campaigns.active_id();
    let here = tab == Some(crate::SettingsTab::Account);
    let asked = &mut root.pages.settings.reload;
    asked.take_if(|asked| !here || asked.campaign != open);
    if root.app.campaigns.poll_folder() {
        campaign_list::commit(root);
    }
    archives::poll(root, kit::menu::any_open(window, cx));
}

pub(crate) fn footer(root: &SplatRoot, list: bool, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let c = &root.app.campaigns;
    let mut lines = vec![];
    let open = c.active_id().map(|id| id.to_string());
    // A new name of a campaign, and the form that Cancel closed.
    lines.extend(kit::acts(
        "campaign-forms",
        c.forms
            .shown(|owner| list || open.as_deref() == Some(owner)),
        cx,
        |r| &mut r.app.campaigns,
        |c| &mut c.forms,
    ));
    if list {
        lines.extend(campaign_list::form_error_inline(root, cx));
    } else if let Some(problem) = super::campaigns::settings_problem(root, cx) {
        lines.push(problem);
    } else if let Some(id) = c.active_id()
        && let Some(error) = c.manifest_error(id)
    {
        let error = campaign_list::file_error(c, id, error);
        lines.push(kit::Message::new(kit::Tone::Error, error).into_any_element());
    }
    if let Some(error) = c
        .switch_error
        .as_deref()
        .or(c.link_error.as_deref())
        .or(root.app.dndbeyond.refresh_error())
    {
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
                allow: |r| r.leave_for_list().is_ok(),
            },
        ));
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
    let host = Host::new(cx, page);
    let dialog = archives::dialog(root, window, cx)
        .or_else(|| account::dialog(&page(root), &host, window, cx));
    let width = root.page_width(window, cx);
    let split = width >= (READER_MEASURE + SCROLL_BAR_WIDTH) * 2. + XL;
    let list = campaign_list::list(root, session, window, cx);
    let scope = super::save::scope(super::save::Single::Account);
    let account = account::render(&mut page(root), &host, scope, split, window, cx);
    let results = footer(root, true, cx);
    let results = revealed(
        &mut root.pages.settings.reveal,
        Reveal::CampaignResults,
        kit::v_flex()
            .w_full()
            .when(!results.is_empty(), |line| line.pt(S))
            .children(results),
    );
    let campaigns = kit::v_flex().child(list).child(results);
    let account = kit::v_flex()
        .child(account)
        .child(this_computer(root, window, cx))
        .child(about(root, cx));
    let pane = kit::Pane::new("settings-campaigns").scroll(&root.pages.settings.scroll);
    let body = if split {
        let left = ((width - XL) / 2.).min(FORM_WIDTH + SCROLL_BAR_WIDTH);
        kit::results::beside_editor(left, window, cx);
        let half = || div().flex_1().min_w_0().h_full();
        let side = kit::Pane::new("settings-account").child(account);
        kit::flex_row()
            .size_full()
            .pt(L)
            .gap(XL)
            .child(half().max_w(left).child(pane.child(campaigns)))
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

pub(crate) fn reload(root: &mut SplatRoot) {
    let list_held = root.leave_campaign().is_err();
    root.app.reload_from_disk(!list_held);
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

fn list_not_read(app: &crate::Splat) -> String {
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
fn this_computer(root: &SplatRoot, window: &Window, cx: &Context<SplatRoot>) -> Div {
    let reload = kit::Button::secondary("settings-reload", "Reload from disk")
        .density(Density::Read)
        .icon(crate::gui::icons::REFRESH)
        .hint("Reload from disk (F5)")
        .on_click(kit::clicked(cx, reload));
    let words = reload_words(root);
    let status = kit::help(words.clone()).id("settings-reload-status");
    kit::v_flex()
        .pt(L)
        .gap(S)
        .child(kit::group_heading("Text and display", 0, true))
        .child(root.text_size_control(window, cx))
        .child(root.touchpad_control(cx))
        .child(root.motion_control(cx))
        .child(kit::group_heading("Files", 0, false))
        .child(kit::button::line([reload]))
        .child(kit::named_target(status, gpui::Role::Status, words))
}

fn about(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::v_flex()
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
            .relative()
            .child(kit::results::keep_clear())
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

pub(crate) fn render_recording(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = root.app.processing.save_state();
    let id = crate::SettingsForm::Recording.id();
    let save = kit::SaveBar::new(id, "Save settings", &state)
        .key(root.pages.save.on_page())
        .on_save(kit::clicked(cx, |root| recording::save(&mut page(root))))
        .on_discard(kit::clicked(cx, |root| recording::discard(&mut page(root))));
    let results = kit::acts(
        "recording-acts",
        root.app.processing.acts.newest_first(),
        cx,
        |root| &mut root.app.processing,
        |processing| &mut processing.acts,
    );
    let shell = recording::Shell {
        save: save.into_any_element(),
        results,
        width: root.page_width(window, cx),
    };
    recording::render(&mut page(root), &Host::new(cx, page), shell, window, cx)
}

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
        .child(form)
        .children(error)
        .into_any_element()
}
