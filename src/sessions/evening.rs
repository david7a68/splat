//! What an evening of play left: the events of the session, and the World notes made meanwhile.
//! The DM adds both to the session's note in one act.
use super::*;
use crate::lookup::ContentIndex;
use crate::sessions::{WHAT_HAPPENED, add_below, insert_in_note, section_text};
use crate::timeline::Kind;
use std::collections::HashSet;

const PEOPLE: &str = "People and places";

/// The World notes that the campaign had when the play of `session` began.
pub(super) struct Before {
    session: Uuid,
    notes: HashSet<Uuid>,
}

/// Each event of the session as one line, with its result. A new day is no event of the evening.
pub fn events_of(book: &Book, session: Uuid) -> Vec<String> {
    let shape = book.shape();
    let events = shape.of_session(Some(session)).iter();
    let events = events.map(|at| &book.events()[*at]);
    let line = |event: &timeline::Event| {
        let result = event
            .result
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        match (event.label(0), result.as_str()) {
            (label, "") => label,
            (label, result) => format!("{label}: {result}"),
        }
    };
    let events = events.filter(|event| event.kind != Kind::Day);
    events.map(line).collect()
}

/// The events that What happened does not name yet, and the links that People and places does not
/// have yet.
fn missing(body: &str, events: &[String], made: &[String]) -> (Vec<String>, Vec<String>) {
    let written = |heading| {
        section_text(body, heading)
            .unwrap_or_default()
            .to_lowercase()
    };
    let (happened, people) = (written(WHAT_HAPPENED), written(PEOPLE));
    let title = |line: &String| line.split(": ").next().unwrap_or_default().to_lowercase();
    let events = events
        .iter()
        .filter(|line| !happened.contains(&title(line)));
    let made = made
        .iter()
        .filter(|link| !people.contains(&link.to_lowercase()));
    (events.cloned().collect(), made.cloned().collect())
}

/// `2 events and 1 new note`.
fn count(events: usize, notes: usize) -> Option<String> {
    let events = (events > 0).then(|| design::count(events, "event", "events"));
    let notes = (notes > 0).then(|| design::count(notes, "new note", "new notes"));
    let both = [events, notes].into_iter().flatten().collect::<Vec<_>>();
    (!both.is_empty()).then(|| both.join(" and "))
}

fn list(lines: &[String]) -> String {
    let lines = lines.iter().map(|line| format!("- {line}"));
    lines.collect::<Vec<_>>().join("\n")
}

impl Sessions {
    /// Remember the World notes that are there when play begins. Play that goes on after a restart
    /// begins again.
    pub fn follow_evening(&mut self, index: &ContentIndex) {
        let Some(session) = self.explicit_play() else {
            return;
        };
        let begun = self.before_play.as_ref();
        if begun.is_none_or(|before| before.session != session) {
            let notes = index.items.iter();
            let notes = notes.filter(|item| crate::world::edit::editable(item, index));
            let notes = notes.map(|item| item.entry.id).collect();
            self.before_play = Some(Before { session, notes });
        }
    }

    /// Links to the World notes made since the play of `session` began.
    fn made_in(&self, session: Uuid, index: &ContentIndex) -> Vec<String> {
        let before = self.before_play.as_ref();
        let Some(before) = before.filter(|before| before.session == session) else {
            return Vec::new();
        };
        let items = index.items.iter().enumerate();
        let made = items.filter(|(_, item)| {
            crate::world::edit::editable(item, index) && !before.notes.contains(&item.entry.id)
        });
        made.map(|(at, _)| index.link_to(at)).collect()
    }

    /// The next steps on the result of End play.
    pub fn offer_evening(&mut self, session: Uuid, book: &Book, index: Option<&ContentIndex>) {
        let Some(at) = self.place_of(session) else {
            return;
        };
        let draft = self.session_draft(session);
        if let Some(body) = draft.map(|draft| draft.body.as_str().to_owned()) {
            let made = index.map(|index| self.made_in(session, index));
            let made = made.unwrap_or_default();
            let (events, made) = missing(&body, &events_of(book, session), &made);
            if let Some(words) = count(events.len(), made.len()) {
                let label = format!("Add {words}");
                let offer = label.clone();
                self.acts.offer_on(play::PLAY, label, move |sessions| {
                    match sessions.add_evening(session, &events, &made) {
                        Ok(()) => sessions.acts.withdraw(play::PLAY, &offer),
                        Err(why) => sessions.acts.refuse(why),
                    }
                });
            }
        }
        let write = move |sessions: &mut Self| sessions.write_what_happened(session);
        self.acts.offer_on(play::PLAY, "Write what happened", write);
        if at == 0 {
            let next = Self::gv_start_new_session;
            self.acts
                .offer_on(play::PLAY, "Prepare the next session", next);
        }
    }

    /// `events` go under What happened, and the links to `made` under People and places. What the
    /// note names there by now stays out.
    pub fn add_evening(
        &mut self,
        session: Uuid,
        events: &[String],
        made: &[String],
    ) -> Result<(), String> {
        self.gv_go_to_note(session)?;
        let draft = self.session_draft(session).ok_or(play::NOT_OPEN)?;
        let body = draft.body.as_str();
        let (events, made) = missing(body, events, made);
        let words = count(events.len(), made.len()).ok_or("The note has all of it already.")?;
        let label = self.label_of(session).unwrap_or_default();
        let said = format!("Added {words} to “{label}”.");
        let mut end = 0;
        self.insert_line(format!("Undo add {words}"), |body| {
            if !made.is_empty() {
                let place = |found: &crate::sessions::Headings<'_>| found.section(PEOPLE);
                add_below(body, place, PEOPLE, &list(&made));
            }
            if !events.is_empty() {
                end = insert_in_note(body, &list(&events));
            }
            Ok(said)
        })?;
        if end > 0 {
            self.show_added(end);
        }
        Ok(())
    }

    /// The keyboard goes to a new line at the end of `What happened`, as Ctrl+J does.
    fn write_what_happened(&mut self, session: Uuid) {
        let found = self.place_of(session).ok_or(play::NO_FILE);
        if let Err(why) = found.and_then(|_| self.gv_go_to_note(session)) {
            return self.acts.refuse(why);
        }
        let opened = self.draft.is_some();
        self.focus_notes = opened.then_some(note::NoteLine::Play);
        self.asks.push(Ask::SessionsPage);
    }
}
