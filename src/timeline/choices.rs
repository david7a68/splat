//! What the Timeline's pickers offer: the sessions (Session of this event, Show one session,
//! Session for new events) and the events (Place after). Each is a [`ChoiceList`], made once
//! for each change of what it lists (`TimelinePage::follow_choices`), never at a frame or a
//! key. A word edit changes only that event's entry (`set_words`). A search
//! reads the list's name index, and a picker asks for the rows in view only.
use super::{Book, Event, Kind};
pub use splat_content::matching::choices::{ChoiceDetail, ChoiceList, ChoiceRow, Found};
#[cfg(any(test, feature = "test-support"))]
pub use splat_content::matching::choices::{ROWS_GIVEN, SEARCHES};
use std::path::Path;
use uuid::Uuid;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many event labels the lists made: a test counts the work, not the time.
    pub static LABELS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The session filter can also select events without a session.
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

/// The sessions, for the Timeline's session pickers: each listed note's id, label and file,
/// its path from the session folder whole (`North/Arrival.md`), so two of one label in two
/// folders show two details.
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

/// The events for Place after, in story order. Each day comes from the book's clock.
pub fn events(book: &Book, sessions: &ChoiceList<Session>) -> ChoiceList<String> {
    ChoiceList::new(
        book.events()
            .iter()
            .zip(book.shape().days())
            .map(|(event, &day)| (event.id.clone(), event_label(event, day, sessions), None)),
    )
}

/// Event `event`'s words in Place after: its label, its day and its session's short label.
pub fn event_label(event: &Event, day: u64, sessions: &ChoiceList<Session>) -> String {
    #[cfg(any(test, feature = "test-support"))]
    LABELS_MADE.with(|count| count.set(count.get() + 1));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_sessions_of_one_label_show_their_paths() {
        // Two sessions of one number and title in two folders show their paths from the
        // session folder, not one file name twice.
        let (north, south) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let sessions = sessions([
            (
                north,
                Path::new("North/Arrival.md"),
                "Session 3 · Arrival".to_owned(),
            ),
            (
                south,
                Path::new("South/Arrival.md"),
                "Session 3 · Arrival".to_owned(),
            ),
        ]);
        assert_eq!(
            [north, south].map(|id| sessions
                .get(&Session::Named(id))
                .and_then(|row| row.detail.clone())),
            [
                Some(ChoiceDetail::File("North/Arrival.md".to_owned())),
                Some(ChoiceDetail::File("South/Arrival.md".to_owned()))
            ],
            "two sessions of one label show their folders"
        );
    }
}
