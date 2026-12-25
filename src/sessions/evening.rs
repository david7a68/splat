//! What an evening of play left: the events of the session, and the World notes made meanwhile.
//! The DM adds both to the session's note in one act.
use super::*;
use crate::lookup::{ContentIndex, Folder, Item, NoteFile};
use crate::sessions::{
    Headings, NotShown, WHAT_HAPPENED, add_below, bare, inserted_in, section_text,
};
use crate::timeline::{Event, Kind};
use splat_content_ui::requests::{Evening, SeenNotes};
use std::collections::HashSet;
use std::ops::Range;

const PEOPLE: &str = "People and places";
const WRITE: &str = "Write what happened";
const NEXT: &str = "Prepare the next session";

/// The World notes that the campaign had when the play of `session` began.
pub(super) struct Before {
    pub(super) session: Uuid,
    notes: SeenNotes,
}

/// What the note does not have yet: each event by id and each World note, with its line.
#[derive(Default)]
struct Left {
    events: Vec<(String, String)>,
    notes: Vec<((Uuid, String), String)>,
}

/// The events of the session. A new day is no event of the evening.
fn events(book: &Book, session: Uuid) -> impl Iterator<Item = &Event> {
    let places = book.shape().of_session(Some(session)).to_vec();
    let events = places.into_iter().map(move |at| &book.events()[at]);
    events.filter(|event| event.kind != Kind::Day)
}

/// The event with its result.
fn line(event: &Event) -> String {
    let result: Vec<_> = event.result.split_whitespace().collect();
    match (event.label(0), result.join(" ")) {
        (label, result) if result.is_empty() => label,
        (label, result) => format!("{label}: {result}"),
    }
}

/// Each event of the session as one line.
pub fn events_of(book: &Book, session: Uuid) -> Vec<String> {
    events(book, session).map(line).collect()
}

/// The events that the words of What happened do not have. They have an event by a link to it, or
/// by a line of its own. One line stands for one event: first for the one with the same result. A
/// line with a link to an event is of that event only.
fn unwritten<'a>(happened: &str, events: impl Iterator<Item = &'a Event>) -> Vec<&'a Event> {
    let linked = timeline::referenced_ids(happened);
    let mut left: Vec<_> = events.filter(|event| !linked.contains(&event.id)).collect();
    let lines = happened.lines();
    let lines = lines.filter(|line| timeline::referenced_ids(line.trim_start()).is_empty());
    let mut lines: Vec<_> = lines.map(|line| bare(line).to_lowercase()).collect();
    let whole = |event: &Event, written: &str| written == line(event).to_lowercase();
    let named = |event: &Event, written: &str| {
        let after = written.strip_prefix(&event.label(0).to_lowercase());
        after.is_some_and(|after| after.is_empty() || after.starts_with(':'))
    };
    for is in [&whole as &dyn Fn(&Event, &str) -> bool, &named] {
        left.retain(|event| {
            let at = lines.iter().position(|written| is(event, written));
            at.map(|at| lines.swap_remove(at)).is_none()
        });
    }
    left
}

/// The events of the session that the words of What happened have.
pub(super) fn written(book: &Book, session: Uuid, happened: &str) -> Vec<String> {
    let left = unwritten(happened, events(book, session));
    let left: HashSet<&str> = left.iter().map(|event| event.id.as_str()).collect();
    let written = events(book, session).filter(|event| !left.contains(event.id.as_str()));
    written.map(|event| event.id.clone()).collect()
}

/// `2 events and 1 new note`.
fn count(events: usize, notes: usize) -> Option<String> {
    let events = (events > 0).then(|| design::count(events, "event", "events"));
    let notes = (notes > 0).then(|| design::count(notes, "new note", "new notes"));
    let both = [events, notes].into_iter().flatten().collect::<Vec<_>>();
    (!both.is_empty()).then(|| both.join(" and "))
}

/// The button of the offer.
fn button(evening: &Evening) -> Option<String> {
    let words = count(evening.events.len(), evening.notes.notes.len())?;
    Some(format!("Add {words}"))
}

/// The campaign's own World notes, with or without a type. Enter on a new link makes one without.
fn world_notes(index: &ContentIndex) -> impl Iterator<Item = (Uuid, String)> {
    let items = index.items.iter().map(AsRef::<Item>::as_ref);
    let notes = items.filter(|item| crate::world::edit::editable_text(item, index));
    notes.map(|item| (item.entry.id, item.entry.path.clone()))
}

/// Puts the lines in the section, or under a new heading, where the note shows them.
fn put<Id>(
    body: &mut String,
    heading: &str,
    lines: &[(Id, String)],
) -> Result<Range<usize>, NotShown> {
    let place = |found: &Headings<'_>| found.section(heading);
    let lines = lines.iter().map(|(_, line)| format!("- {line}"));
    let block = lines.collect::<Vec<_>>().join("\n");
    let at = add_below(body, place, heading, &block);
    inserted_in(body, place, at.clone())?;
    Ok(at)
}

impl Sessions {
    /// Remember the World notes that are there when play begins. Play that goes on after a restart
    /// begins again.
    pub fn follow_evening(&mut self, index: &ContentIndex) {
        let Some(session) = self.explicit_play() else {
            return;
        };
        if self.play.before.is_none() {
            let notes = self.seen(world_notes(index).collect());
            self.play.before = Some(Rc::new(Before { session, notes }));
        }
    }

    /// An act in Splat moved the file of a note, and changed the links to it in the sessions.
    pub fn follow_moved(&mut self, moved: [(Uuid, String); 2]) {
        self.moves.push(moved);
        self.last_scan = None;
    }

    fn seen(&self, notes: Vec<(Uuid, String)>) -> SeenNotes {
        let moves = self.moves.len();
        SeenNotes { notes, moves }
    }

    /// The same notes, with the moves since then. A type gives a note another id in the same file.
    fn moved(&self, seen: &SeenNotes) -> Vec<(Uuid, String)> {
        let mut notes = seen.notes.clone();
        for [from, to] in self.moves.iter().skip(seen.moves) {
            let same = |note: &&mut (Uuid, String)| note.0 == from.0 || note.1 == from.1;
            for note in notes.iter_mut().filter(same) {
                note.clone_from(to);
            }
        }
        notes
    }

    /// The World notes made since the play of `session` began. A note with the id or the file of
    /// one from before is that note.
    fn made_in(&self, session: Uuid, index: &ContentIndex) -> Vec<(Uuid, String)> {
        let before = self.play.before.as_ref();
        let Some(before) = before.filter(|before| before.session == session) else {
            return Vec::new();
        };
        let (ids, files): (HashSet<_>, HashSet<_>) = self.moved(&before.notes).into_iter().unzip();
        world_notes(index)
            .filter(|(id, file)| !ids.contains(id) && !files.contains(file))
            .collect()
    }

    /// What the open note does not have of `evening`. An event that moved to another session and a
    /// World note that is gone are not in it. Each line is as the campaign has it now.
    fn left_of(
        &mut self,
        evening: &Evening,
        book: &Book,
        index: Option<&ContentIndex>,
    ) -> Option<Left> {
        let root = self.campaign_root()?;
        let seen = self.moved(&evening.notes);
        let draft = self.session_draft(evening.session)?;
        let written = |heading| section_text(draft.body.as_str(), heading).unwrap_or_default();
        // A line of the note stands for one of all the events, also when only some are asked for.
        let mut events = unwritten(&written(WHAT_HAPPENED), events(book, evening.session));
        events.retain(|event| evening.events.contains(&event.id));
        let events = events.iter().map(|event| (event.id.clone(), line(event)));
        let mut left = Left {
            events: events.collect(),
            notes: Vec::new(),
        };
        if let Some(index) = index.filter(|_| !seen.is_empty()) {
            let (people, from) = (written(PEOPLE), NoteFile::session(&root, &draft.path));
            let lines = crate::world::lines::lines(&people, "", &HashMap::new());
            let named = lines
                .iter()
                .flat_map(|line| line.resolved_targets(index, Some(&from)));
            let mut named: HashSet<_> = named.collect();
            // Two of the notes can lead to one file: one is gone, and the other took its name.
            let notes = seen.into_iter().filter_map(|note| {
                let at = index.position(note.0);
                let at = at.or_else(|| index.at_location(Folder::Campaign, &note.1))?;
                named.insert(at).then(|| (note, index.link_to(at)))
            });
            left.notes = notes.collect();
        }
        Some(left)
    }

    /// The next steps on the result of End play. It stays on the page until the DM took them.
    pub fn offer_evening(&mut self, session: Uuid, book: &Book, index: Option<&ContentIndex>) {
        if self.place_of(session).is_none() {
            return;
        }
        let made = index.map(|index| self.made_in(session, index));
        let mut evening = Evening {
            session,
            events: events(book, session)
                .map(|event| event.id.clone())
                .collect(),
            notes: self.seen(made.unwrap_or_default()),
        };
        let mut steps = vec![WRITE.to_owned()];
        let left = self.left_of(&evening, book, index).unwrap_or_default();
        evening.events = left.events.into_iter().map(|(id, _)| id).collect();
        evening.notes.notes = left.notes.into_iter().map(|(note, _)| note).collect();
        if let Some(label) = button(&evening) {
            let add = move |sessions: &mut Self| {
                sessions.asks.push(Ask::Evening(evening.clone()));
            };
            steps.push(label.clone());
            self.acts.offer(label, add);
        }
        self.next_steps = Some((session, steps));
        self.offer_next(session, true);
    }

    /// The end of play names a fight that goes on without it.
    pub fn say_open_fight(&mut self, fight: &str) {
        let words = format!("The fight “{fight}” is still open.");
        self.acts.add_words(play::PLAY, &words);
    }

    /// The newest result leads on from here, so it stays.
    fn offer_next(&mut self, session: Uuid, write: bool) {
        if write {
            self.acts
                .offer(WRITE, move |sessions| sessions.write_what_happened(session));
        }
        if self.place_of(session) == Some(0) {
            self.acts.offer(NEXT, |sessions| {
                if let Err(why) = sessions.gv_start_new_session() {
                    sessions.acts.refuse(why);
                }
            });
        }
        self.acts.ask_next();
    }

    /// The steps in a note end when the note is gone. Only the newest session leads to the next one:
    /// a newer session, made or found, ends the step.
    pub(super) fn follow_steps(&mut self) {
        let steps = self.next_steps.as_ref();
        if steps.is_some_and(|(session, _)| self.place_of(*session).is_none())
            && let Some((_, labels)) = self.next_steps.take()
        {
            labels
                .iter()
                .for_each(|label| self.acts.withdraw_all(label));
        }
        let newest = self.notes.first().map(|note| note.id);
        if std::mem::replace(&mut self.newest, newest) != newest {
            self.acts.withdraw_all(NEXT);
        }
    }

    /// The DM pressed the offer. The new result has the steps that come after it, and its Undo gives
    /// the offer back.
    pub fn take_evening(&mut self, evening: &Evening, book: &Book, index: Option<&ContentIndex>) {
        match self.add_evening(evening, book, index) {
            Ok(()) => {
                let ended = self.acts.of(play::PLAY);
                let write = ended.is_some_and(|act| act.offers.iter().any(|(to, _)| to == WRITE));
                self.acts.hand_on(play::PLAY);
                self.offer_next(evening.session, write);
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    /// The events of the session so far go under What happened.
    pub fn add_events(&mut self, session: Uuid, book: &Book) -> Result<(), String> {
        let events = events(book, session).map(|event| event.id.clone());
        let evening = Evening {
            session,
            events: events.collect(),
            notes: SeenNotes::default(),
        };
        self.add_evening(&evening, book, None)
    }

    /// The events go under What happened, and the links to the World notes under People and places.
    /// What the note names there by now stays out.
    fn add_evening(
        &mut self,
        evening: &Evening,
        book: &Book,
        index: Option<&ContentIndex>,
    ) -> Result<(), String> {
        if index.is_none() && !evening.notes.notes.is_empty() {
            return Err("Splat reads the campaign’s notes. Try again in a moment.".into());
        }
        self.gv_go_to_note(evening.session)?;
        let left = self.left_of(evening, book, index).ok_or(play::NOT_OPEN)?;
        let words = count(left.events.len(), left.notes.len()).ok_or("Nothing is left to add.")?;
        let label = self.label_of(evening.session).unwrap_or_default();
        let said = format!("Added {words} to “{label}”.");
        let mut end = 0;
        self.insert_line(format!("Undo add {words}"), |body| {
            if !left.events.is_empty() {
                end = put(body, WHAT_HAPPENED, &left.events)?.end;
            }
            if !left.notes.is_empty() {
                let before = body.len();
                let at = put(body, PEOPLE, &left.notes)?;
                // Links above the events move them down.
                end = match end {
                    0 => at.end,
                    end if at.start <= end => end + body.len() - before,
                    end => end,
                };
            }
            Ok(said)
        })?;
        self.show_added(end);
        Ok(())
    }

    /// The keyboard goes to a new line at the end of `What happened`, as Ctrl+J does.
    fn write_what_happened(&mut self, session: Uuid) {
        let found = self.place_of(session).ok_or(play::NO_FILE);
        if let Err(why) = found.and_then(|_| self.gv_go_to_note(session)) {
            return self.acts.refuse(why);
        }
        self.acts.withdraw_all(WRITE);
        let opened = self.draft.is_some();
        self.focus_notes = opened.then_some(note::NoteLine::Play);
        self.asks.push(Ask::SessionsPage);
    }
}

#[test]
fn each_line_stands_for_one_event() {
    let event = |id: &str, title: &str, result: &str| {
        let mut event = Event::new(id.into(), Kind::Event, None);
        (event.title, event.result) = (title.into(), result.into());
        event
    };
    let events = [
        event("t-1", "Rest", ""),
        event("t-2", "Rest", ""),
        event("t-3", "Ford", ""),
        event("t-4", "Gate", "Open"),
        event("t-5", "Gate", "Shut"),
    ];
    let left = |happened: &str| -> Vec<_> {
        let left = unwritten(happened, events.iter());
        left.iter().map(|event| &event.id[2..]).collect()
    };
    for (happened, ids) in [
        ("", &["1", "2", "3", "4", "5"][..]),
        (
            "- Rest\n\nWaterford burned. Rest and Gate too.",
            &["2", "3", "4", "5"],
        ),
        ("- Rest\n- rest\n* Ford: we swam", &["4", "5"]),
        (
            "- [[Timeline#^t-1|The crossing]]\n- Rest\n- Ford",
            &["4", "5"],
        ),
        // A link says which event the line is of, whatever its title.
        ("- Gate: [[Timeline#^t-4|Open]]", &["1", "2", "3", "5"]),
        // The line with the same result is of that event. Another result does not add it again.
        ("- Gate: Shut", &["1", "2", "3", "4"]),
        ("- Gate: Broken\n- Gate: Shut", &["1", "2", "3"]),
    ] {
        assert_eq!(left(happened), ids, "{happened}");
    }
}
