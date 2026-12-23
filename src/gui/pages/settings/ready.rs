//! The next steps after the DM made or opened a campaign, once, on the page where it was made.
use super::kit;
use crate::Page;
use crate::gui::SplatRoot;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window};

const SESSION: &str = "campaign-session";

/// The page where the open campaign was added.
pub(crate) struct Made {
    on: Page,
    focus: bool,
}

pub(super) fn made(root: &mut SplatRoot) {
    let on = root.app.page;
    let added = root.app.campaigns.added.is_some();
    root.pages.settings.made = added.then_some(Made { on, focus: true });
}

/// The steps end when the DM takes one, starts an encounter or goes to another page.
pub(super) fn poll(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let page = root.app.page;
    let started = root.app.encounters.draft_name().is_some();
    let made = &mut root.pages.settings.made;
    if made.take_if(|made| made.on != page || started).is_some() {
        root.app.campaigns.added = None;
    } else if let Some(made) = made
        && std::mem::take(&mut made.focus)
    {
        kit::pane_step::request(SESSION.into(), window, cx);
    }
}

fn first_session(root: &SplatRoot) -> bool {
    let sessions = &root.app.sessions;
    !sessions.folder_missing()
        && !sessions.gv_locked()
        && sessions.gv_notes().is_empty()
        && !sessions.gv_form_open()
}

pub(super) fn message(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<kit::Message> {
    root.pages.settings.made.as_ref()?;
    let campaigns = &root.app.campaigns;
    let name = campaigns.campaign_label(campaigns.added?)?;
    let first = first_session(root);
    let (state, session) = match first {
        true => ("ready", "New session"),
        false => ("open", "Open Session"),
    };
    let session = kit::Button::primary(SESSION, session).on_click(cx.listener(|root, _, _, cx| {
        root.app.sessions.gv_show_notes();
        if first_session(root) {
            crate::gui::pages::sessions::new_item(root);
        }
        root.show_page(Page::Sessions, cx);
    }));
    let party = kit::Button::secondary("campaign-party", "Add the party")
        .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Party, cx)));
    let build = kit::Button::secondary("campaign-build", "Build an encounter").on_click(
        kit::clicked(cx, |root| {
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
