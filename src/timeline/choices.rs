//! What the Timeline's pickers offer: the sessions (Session of this event, Show one session,
//! Session for new events) and the events (Place after). Each is a [`ChoiceList`], made once
//! for each change of what it lists (`TimelinePage::follow_choices`), never at a frame or a
//! key; an edit of one event's form changes only that event's entry (`set_words`). A search
//! reads the list's name index, and a picker asks for the rows in view only.
use super::{Book, Event, Kind, day_numbers};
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

/// The sessions, for the Timeline's session pickers: each listed note's id, label and file,
/// its path from the session folder whole (`North/Arrival.md`), so two of one label in two
/// folders show two details.
pub fn sessions<'a>(notes: impl IntoIterator<Item = (Uuid, &'a Path, String)>) -> ChoiceList<Uuid> {
    ChoiceList::new(notes.into_iter().map(|(id, path, label)| {
        let file = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        (id, label, Some(file))
    }))
}

/// The events, for Place after: each event's label (`event_label`), in story order, and each
/// one's day. One pass over the events, with the sessions looked up by id.
pub fn events(book: &Book, sessions: &ChoiceList<Uuid>) -> (ChoiceList<String>, Vec<u32>) {
    let days = day_numbers(book.events());
    let list = ChoiceList::new(
        book.events()
            .iter()
            .zip(&days)
            .map(|(event, &day)| (event.id.clone(), event_label(event, day, sessions), None)),
    );
    (list, days)
}

/// Event `event`'s words in Place after: its label, its day and its session's short label.
pub fn event_label(event: &Event, day: u32, sessions: &ChoiceList<Uuid>) -> String {
    #[cfg(any(test, feature = "test-support"))]
    LABELS_MADE.with(|count| count.set(count.get() + 1));
    let mut label = event.label(day);
    if event.kind != Kind::Day && day > 0 {
        label.push_str(&format!(" · Day {day}"));
    }
    if let Some(session) = event.own_session().and_then(|id| sessions.get(&id)) {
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
            [north, south].map(|id| sessions.get(&id).and_then(|row| row.detail.clone())),
            [
                Some(ChoiceDetail::File("North/Arrival.md".to_owned())),
                Some(ChoiceDetail::File("South/Arrival.md".to_owned()))
            ],
            "two sessions of one label show their folders"
        );
    }
}
