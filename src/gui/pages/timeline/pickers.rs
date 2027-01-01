//! The pickers of a session and of an event.
use crate::gui::pages::sessions;
use crate::gui::{SplatRoot, kit};
use crate::timeline::page::Session;
use gpui::{Context, ElementId};
use uuid::Uuid;

impl kit::Identity<SplatRoot> for Session {}

type Sessions = kit::picker::Indexed<SplatRoot, Session, u64>;

/// `no_session`: list the events without a session as a choice too.
pub(super) fn session(
    id: impl Into<ElementId>,
    name: &'static str,
    no_session: bool,
    choose: impl Fn(&mut SplatRoot, Option<Session>) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::Picker<SplatRoot, Sessions> {
    let mut sessions = Sessions::new(|root| {
        let page = &root.app.timeline_page;
        Some((page.session_choices_of?, &page.session_choices))
    });
    if !no_session {
        sessions = sessions.excluding(Session::Unassigned);
    }
    kit::Picker::new(id, name, sessions, cx)
        .search_name("Find a session")
        .on_pick(move |root, pick, _, cx| {
            let session = match pick {
                kit::Pick::Row(session) => Some(session),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            choose(root, session);
            cx.notify();
            kit::Answer::Took
        })
}

pub(super) fn new_session(
    id: impl Into<ElementId>,
    root: &SplatRoot,
    cx: &Context<SplatRoot>,
) -> kit::Link {
    let label = sessions::new_label(&root.app.sessions);
    kit::Link::new(id, format!("{label}…"))
        .name(label)
        .blocked(sessions::locked(root))
        .on_click(kit::clicked(cx, sessions::planner::start_new_session))
}

pub(super) fn session_words(root: &SplatRoot, id: Uuid) -> Option<String> {
    let list = &root.app.timeline_page.session_choices;
    list.get(&Session::Named(id)).map(|row| row.words)
}

pub(super) fn place_after(id: String) -> impl kit::PickerSource<SplatRoot, Key = String> {
    kit::picker::Indexed::new(|root: &SplatRoot| {
        let page = &root.app.timeline_page;
        Some((page.event_choices_of?, &page.event_choices))
    })
    .excluding(id)
    .place_label("Event")
}
