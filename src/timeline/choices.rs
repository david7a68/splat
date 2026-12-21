//! The sessions and the events that the pickers list.
use super::{Book, Event, Kind};
pub use splat_content::matching::choices::{ChoiceDetail, ChoiceList, ChoiceRow, Found};
#[cfg(any(test, feature = "test-support"))]
pub use splat_content::matching::choices::{ROWS_GIVEN, SEARCHES};
use std::path::Path;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Session {
    Named(Uuid),
    Unassigned,
}

impl Session {
    pub fn id(self) -> Option<Uuid> {
        match self {
            Self::Named(id) => Some(id),
            Self::Unassigned => None,
        }
    }

    pub fn includes(self, event: &Event) -> bool {
        event.is_in(self.id())
    }
}

pub fn sessions<'a>(
    notes: impl IntoIterator<Item = (Uuid, &'a Path, String)>,
) -> ChoiceList<Session> {
    let mut notes = notes.into_iter().peekable();
    let unassigned = notes
        .peek()
        .map(|_| (Session::Unassigned, "Unassigned".to_owned(), None));
    ChoiceList::new(unassigned.into_iter().chain(notes.map(|(id, path, label)| {
        let file = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        (Session::Named(id), label, Some(file))
    })))
}

pub fn events(book: &Book, sessions: &ChoiceList<Session>) -> ChoiceList<String> {
    ChoiceList::new(
        book.events()
            .iter()
            .zip(book.shape().days())
            .map(|(event, &day)| (event.id.clone(), event_label(event, day, sessions), None)),
    )
}

pub fn event_label(event: &Event, day: u64, sessions: &ChoiceList<Session>) -> String {
    let mut label = event.label(day);
    if event.kind != Kind::Day && day > 0 {
        label.push_str(&format!(" · Day {day}"));
    }
    if let Some(session) = event
        .own_session()
        .and_then(|id| sessions.get(&Session::Named(id)))
    {
        label.push_str(&format!(
            " · {}",
            super::page::short_session(&session.words)
        ));
    }
    label
}
