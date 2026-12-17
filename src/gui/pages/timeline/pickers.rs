//! The Timeline's pickers' sources: the sessions (Session of this event, Show one session,
//! Session for new events) and the events (Place after). Each reads a list the page made once
//! for each change of what it lists (`TimelinePage::follow_choices`): a search reads its name
//! index, and a picker asks for the rows in view only.
use crate::gui::{SplatRoot, kit};
use crate::timeline::page::Session;
use gpui::{Context, ElementId};
use uuid::Uuid;

type Sessions = kit::picker::Indexed<SplatRoot, Session, u64>;

/// The campaign’s sessions. Duplicate titles show the path from the session folder.
pub(super) fn sessions() -> Sessions {
    kit::picker::Indexed::new(|root: &SplatRoot| {
        let page = &root.app.timeline_page;
        Some((page.session_choices_of?, &page.session_choices))
    })
}

/// A picker that gives `choose` one named session, or none from its `clear` row.
pub(super) fn one_session(
    id: impl Into<ElementId>,
    name: &'static str,
    choose: impl Fn(&mut SplatRoot, Option<Uuid>) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::Picker<SplatRoot, Sessions> {
    kit::Picker::new(id, name, sessions().excluding(Session::Unassigned), cx)
        .search_name("Find a session")
        .on_pick(move |root, pick, _, cx| {
            let session = match pick {
                kit::Pick::Row(session) => session.id(),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            choose(root, session);
            cx.notify();
            kit::Answer::Took
        })
}

/// The words of session `id` in the list, if it is there.
pub(super) fn session_words(root: &SplatRoot, id: Uuid) -> Option<String> {
    let list = &root.app.timeline_page.session_choices;
    list.get(&Session::Named(id)).map(|row| row.words)
}

/// Every event except the one being placed.
pub(super) fn place_after(id: String) -> impl kit::PickerSource<SplatRoot, Key = String> {
    kit::picker::Indexed::new(|root: &SplatRoot| {
        let page = &root.app.timeline_page;
        Some((page.event_choices_of?, &page.event_choices))
    })
    .excluding(id)
    .place_label("Event")
}

/// The words of event `id` in Place after's list, if it is there.
pub(super) fn event_words(root: &SplatRoot, id: &str) -> Option<String> {
    let list = &root.app.timeline_page.event_choices;
    list.get(&id.to_owned()).map(|row| row.words)
}
