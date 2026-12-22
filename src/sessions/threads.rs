//! A World reader shows open tasks from the note being played. Carry over owns the
//! section rule. Earlier sessions are sources for reading only.
use super::{Played, Sessions, carry, kept::OfSession, plan::NoteSource};
use crate::{
    lookup::{ContentIndex, NoteFile},
    note_editor::comments::{Commented, without_comments},
    sessions::{ActFault, Apply, Draft, Kind, Note, headings, task_mark, task_parts},
    world::{self, Go},
};
use std::{collections::HashMap, sync::Arc};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    start: usize,
    mark: std::ops::Range<usize>,
    line: String,
    pub words: String,
}

/// A snapshot of the section. A press carries its session and original line.
pub struct Threads {
    pub session: Uuid,
    pub source: Uuid,
    pub heading: &'static str,
    pub label: String,
    by_entry: HashMap<Uuid, Vec<Thread>>,
}

fn open(body: &str) -> (&'static str, Vec<Thread>) {
    let found = headings(body);
    let heading = carry::threads_heading(&found);
    let Some(section) = found.section(heading) else {
        return (heading, Vec::new());
    };
    let comments = Commented::of(body);
    let lines = found
        .blocks(section.words)
        .filter_map(|block| {
            let Kind::Words(line) = block.kind else {
                return None;
            };
            if comments.holds(block.lines.start) {
                return None;
            }
            let visible = without_comments(line);
            let (false, words) = task_parts(&visible)? else {
                return None;
            };
            Some(Thread {
                start: block.lines.start,
                mark: task_mark(line, block.lines.start, &comments)?,
                line: line.to_owned(),
                words: crate::sessions::plain_links(crate::sessions::task_text(words)),
            })
        })
        .collect();
    (heading, lines)
}

fn linked(index: &ContentIndex, source: &NoteFile, line: &str) -> Vec<Uuid> {
    let mut ids = world::visible_links(line)
        .filter_map(|(_, embed, target)| {
            if embed {
                return None;
            }
            let Go::Item(at, _) = index.resolve_link(&target, Some(source)) else {
                return None;
            };
            Some(index.items[at].entry.id)
        })
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    ids
}

impl Threads {
    pub fn on(&self, entry: Uuid) -> &[Thread] {
        self.by_entry.get(&entry).map_or(&[], Vec::as_slice)
    }

    fn read(
        session: Uuid,
        label: String,
        source: &NoteFile,
        body: &str,
        index: &ContentIndex,
    ) -> Self {
        let (heading, lines) = open(body);
        let mut by_entry = HashMap::<Uuid, Vec<Thread>>::new();
        for line in lines {
            for entry in linked(index, source, &line.line) {
                by_entry.entry(entry).or_default().push(line.clone());
            }
        }
        Self {
            session,
            source: source.id(),
            label,
            heading,
            by_entry,
        }
    }
}

pub enum Edit {
    Add(String),
    Complete(Thread),
}

impl Edit {
    fn patch(&self, body: &str) -> Option<String> {
        let (heading, lines) = open(body);
        let mut after = body.to_owned();
        match self {
            Self::Complete(thread) => {
                // An open task must still have this exact text at the original byte offset.
                if !lines.contains(thread) {
                    return None;
                }
                after.replace_range(thread.mark.clone(), "x");
            }
            Self::Add(words) => {
                let words = words.trim();
                if words.is_empty() || words.contains(['\r', '\n']) {
                    return None;
                }
                let line = format!("- [ ] {words}");
                let (_, _, range) = carry::add_below(&mut after, heading, &line);
                if !open(&after)
                    .1
                    .iter()
                    .any(|new| new.start == range.start && new.line == line)
                {
                    return None;
                }
            }
        }
        Some(after)
    }
}

#[test]
fn completing_a_thread_changes_only_its_visible_box() {
    for hidden in ["%%[é]%%", "%%[ ]%%", "%%[a]%%", ""] {
        let body = format!("## Open threads\n- {hidden}[ ] Ask [[Ira]] %% [ ] %%\n");
        let (_, threads) = open(&body);
        let [thread] = threads.as_slice() else {
            panic!("expected one open thread in {body:?}");
        };
        let complete = Edit::Complete(thread.clone());
        assert_eq!(
            complete.patch(&body),
            Some(body.replace("[ ] Ask", "[x] Ask"))
        );
        assert_eq!(complete.patch(&body.replace("Ira", "Uma")), None);
    }
    // A comment interrupts the box itself. A later box belongs to the words.
    assert!(
        open("## Open threads\n- [%%note%% ] Ask [[Ira]] [ ]\n")
            .1
            .is_empty()
    );
}

#[derive(Default)]
pub(super) struct State {
    cache: Option<((Uuid, NoteSource, u64), Arc<Threads>)>,
    /// The note of the last act, and the session's words after it.
    done: Option<(Uuid, String)>,
}

impl Sessions {
    pub fn open_threads(&mut self, index: &ContentIndex) -> Option<Arc<Threads>> {
        let Played::Session(session) = self.played_session() else {
            return None;
        };
        let note = self.gv_note_of(session)?;
        if !note.also.is_empty() {
            return None;
        }
        let path = note.path.clone();
        let seen = self.note_source(session, &path);
        let key = (session, seen, index.generation());
        if let Some((old, view)) = &self.threads.cache
            && *old == key
        {
            return Some(view.clone());
        }
        let label = self.gv_note_of(session)?.label();
        let body = self.source_words(session, seen)?;
        let root = self.campaign_root()?;
        let source = NoteFile::session(&root, &path);
        let view = Arc::new(Threads::read(session, label, &source, body, index));
        let ended = self
            .threads
            .done
            .as_ref()
            .filter(|(_, after)| after != body);
        let ended = ended.map(|(subject, _)| subject.to_string());
        if let Some(subject) = ended {
            self.threads.done = None;
            self.thread_acts.changed(subject);
        }
        self.threads.cache = Some((key, view.clone()));
        Some(view)
    }

    /// Another note may be open on Sessions. Never change that selection or borrow its words.
    fn with_thread_note<R>(
        &mut self,
        session: Uuid,
        act: impl FnOnce(&mut Draft) -> Result<R, ActFault>,
    ) -> Result<R, ActFault> {
        if self.played_session() != Played::Session(session) || self.draft_held() {
            return Err(ActFault::Changed);
        }
        let note = self.gv_note_of(session).ok_or(ActFault::Missing)?;
        if !note.also.is_empty() {
            return Err(ActFault::OtherNote);
        }
        let path = note.path.clone();
        let result = if let Some(draft) = self.session_draft(session) {
            if draft.path != path {
                return Err(ActFault::Changed);
            }
            act(draft)
        } else {
            let mut draft = Draft::open_for(&path, Some(session))
                .map_err(ActFault::from)?
                .in_campaign(self.campaign_root().as_deref());
            let result = act(&mut draft);
            self.read_note_again(session, &path);
            result
        };
        self.threads.cache = None;
        result
    }

    pub fn change_thread(
        &mut self,
        index: &ContentIndex,
        session: Uuid,
        subject: Uuid,
        change: Edit,
    ) -> bool {
        let (done, undo_words, words) = match &change {
            Edit::Complete(thread) => ("Ticked", "Undo tick thread", &thread.line),
            Edit::Add(words) => ("Added", "Undo add thread", words),
        };
        let (Some(root), Some(note)) = (self.campaign_root(), self.gv_note_of(session)) else {
            return false;
        };
        let subjects = linked(index, &NoteFile::session(&root, &note.path), words);
        if !subjects.contains(&subject) {
            self.thread_acts
                .refuse("Include a link to this note in the thread.");
            return false;
        }
        let result = self.with_thread_note(session, |draft| {
            draft.apply(session, Apply::Now, |body| change.patch(body))
        });
        match result {
            // Words that wait for a save need the open draft that holds them.
            Err(ActFault::NotSaved(why, _)) if self.session_draft(session).is_none() => {
                self.thread_acts.refuse(why.to_string());
                false
            }
            Ok(undo) | Err(ActFault::NotSaved(_, undo)) => {
                let label = self
                    .gv_note_of(session)
                    .map(Note::label)
                    .unwrap_or_default();
                let mut said = format!("{done} thread in {label}.");
                if (self.draft.as_ref()).is_some_and(|draft| undo.waits(draft)) {
                    said += " The thread is in the session draft. Save the session note.";
                }
                self.threads.done = Some((subject, undo.after().to_owned()));
                self.thread_acts
                    .done(subject.to_string(), said, undo_words, move |sessions| {
                        sessions
                            .with_thread_note(session, |draft| undo.undo(draft))
                            .map_err(|fault| fault.words().to_owned())
                    });
                true
            }
            Err(fault) => {
                self.thread_acts.refuse(fault.words());
                false
            }
        }
    }
}
