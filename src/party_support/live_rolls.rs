//! The last messages delivered to this DM. The broker owns the dice and totals.
//! These never enter a character, note, run, draft or local cache.
use crate::design::memo::{Changed, Revised, Revision};
use crate::party_stream::{Event, Roll};
use crate::party_sync::Reader;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

const LIMIT: usize = 50;
type Rows = Arc<VecDeque<Arc<Entry>>>;

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Waiting,
    Live,
    Interrupted,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Report {
    Roll(Roll),
    Lost,
    Reconnected,
}

pub struct Entry {
    pub time: String,
    pub report: Report,
}

/// Owned by one account and campaign (the reader's scope), then by the played session.
/// A duplicate id can reappear after the socket that sent it is gone.
#[derive(Default)]
pub struct History {
    scope: Revised<()>,
    rows: Revised<Rows>,
    ids: VecDeque<String>,
    pending: usize,
}

impl History {
    fn clear(&mut self) {
        self.rows = Revised::default();
        self.scope = Revised::new(());
        self.pending = 0;
        // Keep the replay guard. A late copy still belongs to the earlier session.
    }

    pub fn entries(&self) -> &VecDeque<Arc<Entry>> {
        &self.rows
    }

    pub fn unread(&self) -> usize {
        self.rows
            .iter()
            .take(self.pending)
            .filter(|entry| matches!(entry.report, Report::Roll(_)))
            .count()
    }

    pub fn revision(&self) -> Revision {
        self.rows.revision()
    }

    /// A deferred paint may acknowledge only the batch it actually displayed.
    pub fn read(&mut self, shown: Revision) -> bool {
        if self.pending > 0 && shown == self.revision() {
            self.pending = 0;
            return true;
        }
        false
    }

    fn push(&mut self, report: Report) {
        if let Report::Roll(roll) = &report
            && !roll.event.is_empty()
        {
            if self.ids.contains(&roll.event) {
                return;
            }
            self.ids.push_back(roll.event.clone());
            if self.ids.len() > 256 {
                self.ids.pop_front();
            }
        }
        self.rows.revise(|rows| {
            let rows = Arc::make_mut(rows);
            rows.push_front(Arc::new(Entry {
                time: crate::hermetic::local_clock(),
                report,
            }));
            rows.truncate(LIMIT);
            Changed::Yes
        });
        self.pending = (self.pending + 1).min(LIMIT);
    }
}

/// Each scrollable view follows the live list at the top and pins its own copy below.
/// A new campaign, account or session invalidates every old view, even a hidden tab.
#[derive(Default)]
pub struct Reading {
    pinned: Option<(Revision, Rows)>,
}

impl Reading {
    pub fn rows(&mut self, history: &History, at_top: bool) -> &VecDeque<Arc<Entry>> {
        let scope = history.scope.revision();
        let (owner, rows) = self
            .pinned
            .get_or_insert_with(|| (scope, Arc::clone(&history.rows)));
        if at_top || *owner != scope {
            *owner = scope;
            *rows = Arc::clone(&history.rows);
        }
        rows
    }
}

impl Reader {
    pub fn session_changed(&mut self) {
        self.rolls.clear();
        if self.connection == Connection::Interrupted {
            self.rolls.push(Report::Lost);
        }
    }

    pub fn refresh_failed(&mut self) {
        if self.signed_in() && self.connection == Connection::Waiting {
            self.receive(Event::Closed);
        }
    }

    pub fn signed_in(&self) -> bool {
        self.scope.as_ref().is_some_and(|s| s.connected)
    }

    pub fn stream_open(&self) -> bool {
        self.connection == Connection::Live
    }

    pub(super) fn receive(&mut self, event: Event) {
        match event {
            Event::Open => {
                if self.connection == Connection::Interrupted {
                    self.rolls.push(Report::Reconnected);
                }
                self.connection = Connection::Live;
                self.inventory.invalidate();
                self.stream_failures = 0;
                self.reconnect_at = None;
                self.refresh_requested = true;
                self.next = None;
            }
            Event::Refresh => {
                self.stream = None;
                self.connection = Connection::Waiting;
            }
            Event::Closed => {
                self.stream = None;
                if self.connection != Connection::Interrupted {
                    self.rolls.push(Report::Lost);
                }
                self.connection = Connection::Interrupted;
                self.stream_failures = self.stream_failures.saturating_add(1);
                self.reconnect_at = Some(
                    Instant::now() + Duration::from_secs(2u64.pow(self.stream_failures.min(5))),
                );
            }
            Event::Changed(id) => self.note_change(&id),
            Event::Roll(roll) => self.rolls.push(Report::Roll(roll)),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_message(&mut self, text: &str, campaign: &str, user: &str) {
        for event in crate::party_stream::events(text, campaign, user) {
            self.receive(event);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_connection(&mut self, connected: bool) {
        self.receive(if connected {
            Event::Open
        } else {
            Event::Closed
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_rolls_are_reports_and_survive_a_socket_change_only_in_the_same_session() {
        let mut reader = Reader::default();
        let roll = |reader: &mut Reader, id: usize| {
            reader.simulate_message(&format!(r#"{{"id":"{id}","gameId":12,"eventType":"dice/roll/fulfilled","messageScope":"gameId","messageTarget":"12","data":{{"context":{{"name":"Iselle"}},"action":"Stealth","rolls":[{{"rollType":"check","result":{{"total":19}}}}]}}}}"#),"12","2");
        };
        reader.receive(Event::Open);
        reader.refresh_requested = false;
        roll(&mut reader, 1);
        assert!(!reader.refresh_requested && reader.changed.is_empty());
        reader.receive(Event::Refresh);
        reader.receive(Event::Open);
        assert_eq!(reader.rolls.entries().len(), 1);
        reader.receive(Event::Closed);
        reader.receive(Event::Closed);
        assert!(!reader.stream_open());
        reader.receive(Event::Open);
        roll(&mut reader, 1);
        roll(&mut reader, 2);
        let rows = reader.rolls.entries();
        assert_eq!(rows.len(), 4);
        assert!(matches!(rows[0].report, Report::Roll(ref r) if r.total == 19));
        assert_eq!(rows[1].report, Report::Reconnected);
        assert_eq!(rows[2].report, Report::Lost);
        assert_eq!(reader.rolls.unread(), 2);
        let mut view = Reading::default();
        assert_eq!(view.rows(&reader.rolls, true).len(), 4);
        let prior = reader.rolls.revision();
        assert!(reader.rolls.read(prior));
        for id in 3..=60 {
            roll(&mut reader, id);
        }
        assert_eq!(reader.rolls.entries().len(), LIMIT);
        assert_eq!(reader.rolls.unread(), LIMIT);
        assert!(!reader.rolls.read(prior));
        assert_eq!(view.rows(&reader.rolls, false).len(), 4);
        reader.session_changed();
        assert!(view.rows(&reader.rolls, false).is_empty());
        roll(&mut reader, 60);
        assert!(reader.rolls.entries().is_empty());
        assert_eq!(reader.rolls.unread(), 0);
        roll(&mut reader, 61);
        reader.session_changed();
        assert!(reader.rolls.entries().is_empty());
    }
}
