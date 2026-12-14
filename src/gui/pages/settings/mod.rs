//! Settings → Campaigns and account, and Recording and processing (state: `src/settings.rs`,
//! `src/campaigns.rs`). The shell draws the header, the tabs
//! and touchpad sample (`SplatRoot::touchpad_control`).
//!
//! Each group owns its results. The groups stack in a single scroll when narrow.
pub(crate) mod account;
mod archives;
pub(crate) mod campaign_list;
mod recording;
#[cfg(test)]
mod tests;

use crate::campaigns::CampaignAct;
use crate::design::outcome::{Messages, PaneFrame, plain::PlainLine};
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Pane};
use crate::gui::theme::{FORM_WIDTH, L, READER_MEASURE, SCROLL_BAR_WIDTH, XL};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

/// Every destructive Settings question names what its safe choice keeps.
enum Keep {
    Connection,
    SignIn,
    Archives,
    Key,
    SavedKeys,
    Changes,
}

impl Keep {
    fn button(self, id: &'static str) -> kit::Button {
        let object = match self {
            Self::Connection => "connection",
            Self::SignIn => "sign-in",
            Self::Archives => "archives",
            Self::Key => "key",
            Self::SavedKeys => "saved keys",
            Self::Changes => "changes",
        };
        kit::Button::secondary(id, format!("Keep the {object}"))
    }
}

/// This area's GPUI-only state, kept in `root.pages.settings`.
#[derive(Default)]
pub struct State {
    archives: Option<archives::Cleanup>,
    scan: Option<archives::Scan>,
    disconnect: bool,
    /// The DM opened the sign-in form.
    account_open: bool,
    /// `How to get your sign-in cookie` is open.
    pub(crate) cookie_help_open: bool,
    touchpad_open: bool,
    /// The add form's name field takes the keyboard in the next frame.
    pub(crate) focus_name: bool,
    /// `Add from D&D Beyond` is open (`None`: open while there is no campaign).
    pub(crate) import_open: Option<bool>,
    /// The campaign column's scroll (wide: its pane; narrow: the tab's one pane), which a form
    /// that just opened brings into view (`reveal`).
    pub(crate) scroll: gpui::ScrollHandle,
    /// The target of a link or newly opened section, brought into view once.
    pub(crate) reveal: Option<Reveal>,
    /// Recording and processing's own state.
    pub(crate) recording: recording::State,
}

/// A destination within a scrolling Settings pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reveal {
    /// The import form under the D&D Beyond campaign the DM pressed Add… on.
    Import,
    /// The account form, opened for the sign-in cookie.
    Connect,
    /// The rail's failed switch leads to the reason below the campaign list.
    CampaignResults,
    Touchpad,
}

/// `Connect…` and the add form's `connect your account`: the account group shows its
/// whole form, the cookie field takes the keyboard, and the form comes into view.
pub(crate) fn open_connect(root: &mut SplatRoot) {
    root.pages.settings.account_open = true;
    root.pages.settings.reveal = Some(Reveal::Connect);
}

/// Bring the requested destination into view this frame.
pub(crate) fn revealed(root: &mut SplatRoot, which: Reveal, element: AnyElement) -> AnyElement {
    if root.pages.settings.reveal != Some(which) {
        return element;
    }
    root.pages.settings.reveal = None;
    kit::reveal::revealed(element, Some(kit::reveal::Align::Least))
}

/// Ctrl+S on Settings (`pages::save_key`): the shown tab's Save, exactly when its button can.
pub(crate) fn save_key(root: &mut SplatRoot) {
    match root.app.settings_tab {
        crate::SettingsTab::Account => {
            campaign_list::save_details_key(root);
        }
        crate::SettingsTab::Recording => recording::save(root),
    }
}

/// Once per frame, before anything draws.
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.app.page != crate::Page::Settings
        || root.app.settings_tab != crate::SettingsTab::Recording
    {
        root.pages.settings.recording.shown = false;
        root.app.processing.clear_focus();
    }
    archives::poll(root, kit::menu::any_open(window, cx));
}

/// The campaign messages of a footer (`Campaigns::footer_messages`), then the account's
/// (`with_account`, the narrow Settings tab's one footer), then D&D Beyond's, as plain lines in the
/// footer's order. `list`: Settings, where the add results belong. `link`: the open campaign on
/// Link and folder, whose link result shows.
pub(crate) fn campaign_lines(
    root: &SplatRoot,
    list: bool,
    with_account: bool,
    link: Option<uuid::Uuid>,
    blocked: Option<&str>,
) -> Vec<PlainLine<CampaignAct>> {
    let frame = PaneFrame::new();
    let mut messages = Messages::<CampaignAct>::new();
    root.app
        .campaigns
        .footer_messages(&frame, &mut messages, list, blocked);
    if with_account {
        root.app.settings.footer_messages(&mut messages);
    }
    root.app
        .dndbeyond
        .footer_messages(&frame, &mut messages, link);
    messages.into_plain()
}

/// The account's footer lines (`Settings::footer_messages`).
fn account_lines(root: &SplatRoot) -> Vec<PlainLine<CampaignAct>> {
    let mut messages = Messages::<CampaignAct>::new();
    root.app.settings.footer_messages(&mut messages);
    messages.into_plain()
}

/// A root handler for a kit part that gives no event (Enter in a field, Escape in a dialog).
pub(crate) fn act(
    cx: &mut Context<SplatRoot>,
    handler: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let listener = cx.listener(move |root, _: &(), window, cx| handler(root, window, cx));
    move |window, cx| listener(&(), window, cx)
}

/// The lines as footer messages; a press goes to `Campaigns::footer_act`.
pub(crate) fn footer(
    id: &'static str,
    scope: &kit::UndoScope,
    lines: Vec<PlainLine<CampaignAct>>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        id,
        scope,
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            if press.id == CampaignAct::UndoLink {
                if let Some(ticket) = press.ticket {
                    let crate::Splat {
                        dndbeyond,
                        campaigns,
                        ..
                    } = &mut root.app;
                    dndbeyond.undo_link(campaigns, ticket);
                }
            } else {
                root.app.campaigns.footer_act(press);
            }
            cx.notify();
        }),
    )
}

/// Settings → Campaigns and account.
pub(crate) fn render_account(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let blocked = root.app.blocked_switch();
    let (_, session) = root.app.settings.campaign_session();
    let dialog = archives::dialog(root, window, cx).or_else(|| account::dialog(root, window, cx));
    let wide = root.page_width(window, cx) >= (READER_MEASURE + SCROLL_BAR_WIDTH) * 2.0 + XL;
    let list = campaign_list::list(root, session, blocked, !wide, window, cx);
    let account = account::render(root, wide, window, cx);
    // Keep the campaign fields under the same scroll id when the account moves below them.
    let campaigns = Pane::new("settings-campaigns")
        .flush()
        .scroll(&root.pages.settings.scroll);
    let (scope, footer_id) = if wide {
        ("settings-campaigns", "settings-campaign-footer")
    } else {
        ("settings-narrow", "settings-footer")
    };
    let scope = kit::UndoScope::new(scope);
    let results = footer(
        footer_id,
        &scope,
        campaign_lines(root, true, false, None, blocked),
        cx,
    );
    let results = revealed(
        root,
        Reveal::CampaignResults,
        kit::v_flex().w_full().children(results).into_any_element(),
    );
    let campaigns = campaigns.scope(&scope);
    let body = if wide {
        let account_lines = account_lines(root);
        let campaigns = campaigns.child(list).child(results);
        let scope = kit::UndoScope::new("settings-account");
        let mut account_pane = Pane::new("settings-account")
            .flush()
            .scope(&scope)
            .child(account);
        for line in footer("settings-account-footer", &scope, account_lines, cx) {
            account_pane = account_pane.child(line);
        }
        account_pane = account_pane.child(about(root, cx));
        kit::flex_row()
            .size_full()
            .pt(L)
            .gap(XL)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(FORM_WIDTH + SCROLL_BAR_WIDTH)
                    .h_full()
                    .child(campaigns),
            )
            .child(div().flex_1().min_w_0().h_full().child(account_pane))
            .into_any_element()
    } else {
        let column = kit::v_flex()
            .w_full()
            .child(kit::gap(L))
            .child(list)
            .child(results)
            .child(account)
            .children(footer(
                "settings-account-footer",
                &scope,
                account_lines(root),
                cx,
            ))
            .child(about(root, cx));
        let pane = campaigns.child(column.max_w(FORM_WIDTH));
        pane.into_any_element()
    };
    // A reveal this frame did not draw (its form went with a resize) ends here, so it never
    // scrolls the page later.
    root.pages.settings.reveal = None;
    div()
        .size_full()
        .child(body)
        .children(dialog)
        .into_any_element()
}

/// About Splat, at the end of the account column: `Splat 0.1.0`, then `Keys` (the Keys panel,
/// as F1 opens it) and `Report a problem` (`gui::keys`), with what the report does.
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
            kit::flex_row()
                .flex_wrap()
                .items_start()
                .gap(L)
                .child(
                    kit::Button::quiet("settings-keys", "Keys")
                        .density(crate::gui::theme::Density::Read)
                        .line_start()
                        .key("F1")
                        .hint("The keys of each page and of every page")
                        .on_click(cx.listener(|root, _, window, cx| {
                            crate::gui::keys::toggle(root, window, cx);
                        })),
                )
                .child(crate::gui::keys::report_section(
                    root,
                    "settings-report-problem",
                    cx,
                )),
        )
        .child(touchpad)
        .into_any_element()
}

/// Settings → Recording and processing (`ProcessingSettings::pane`).
pub(crate) fn render_recording(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    recording::render(root, window, cx)
}

/// The shared local add form for pages that need a campaign
/// (`Campaigns::show_add_form`, `form_error_inline`).
pub(crate) fn render_add_campaign_form(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.campaigns.import_open() {
        root.app.campaigns.focus_add();
    }
    root.app.campaigns.set_form_open(true);
    let locked = root.app.campaigns.list_lock(root.app.blocked_switch());
    let form = campaign_list::add_form(root, true, locked, cx);
    let error = campaign_list::form_error_inline(root, cx);
    kit::v_flex()
        .w_full()
        .pl(crate::gui::theme::S)
        .child(form)
        .children(error)
        .into_any_element()
}
