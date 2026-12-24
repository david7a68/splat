//! The next steps after the DM made or opened a campaign, once, on the page where it was made.
use super::kit;
use crate::Page;
use crate::gui::SplatRoot;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window};

const SESSION: &str = "campaign-session";

/// The campaign that the DM added, and the page where it was.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Made {
    campaign: uuid::Uuid,
    on: Page,
}

/// The steps start on the page where the campaign was added. They end when the DM takes one
/// (`next`), starts an encounter or goes to another page.
pub(super) fn poll(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let page = root.app.page;
    let added = root.app.campaigns.added;
    let made = &mut root.pages.settings.made;
    if made.map(|made| made.campaign) != added {
        *made = added.map(|campaign| Made { campaign, on: page });
        if made.is_some() {
            kit::pane_step::request(SESSION.into(), window, cx);
        }
    }
    let started = root.app.encounters.draft_name().is_some();
    if made.is_some_and(|made| made.on != page || started) {
        *made = None;
        root.app.campaigns.added = None;
    }
}

/// The DM took a step, also one that stays on this page.
fn next(root: &mut SplatRoot) {
    root.app.campaigns.added = None;
}

fn first_session(root: &SplatRoot) -> bool {
    let sessions = &root.app.sessions;
    !sessions.folder_missing()
        && !sessions.gv_locked()
        && sessions.gv_notes().is_empty()
        && !sessions.gv_form_open()
}

pub(super) fn message(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<kit::Message> {
    let made = root.pages.settings.made?;
    let name = root.app.campaigns.campaign_label(made.campaign)?;
    let first = first_session(root);
    let (state, session) = match first {
        true => ("ready", "New session"),
        false => ("open", "Open Session"),
    };
    let session = kit::Button::primary(SESSION, session).on_click(cx.listener(|root, _, _, cx| {
        next(root);
        root.app.sessions.gv_show_notes();
        if first_session(root) {
            crate::gui::pages::sessions::new_item(root);
        }
        root.show_page(Page::Sessions, cx);
    }));
    let party = kit::Button::secondary("campaign-party", "Add the party").on_click(cx.listener(
        |root, _, _, cx| {
            next(root);
            root.show_page(Page::Party, cx);
        },
    ));
    let build = kit::Button::secondary("campaign-build", "Build an encounter").on_click(
        kit::clicked(cx, |root| {
            next(root);
            let asks = &mut root.app.encounters.asks;
            asks.push(crate::requests::Ask::NewEncounter);
        }),
    );
    let words = format!("“{name}” is {state}.");
    let message = kit::Message::new(kit::Tone::Info, words).action(session);
    Some(message.action(party).action(build))
}

/// Settings shows the steps with the results of its campaigns.
pub(crate) fn notice(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    let message = message(root, cx).filter(|_| root.app.page != Page::Settings)?;
    Some(kit::status::page_notice().child(message).into_any_element())
}
