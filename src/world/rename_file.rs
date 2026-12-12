//! `Rename the file to <name>.md`, from the press to its end (#1150): one owner for the app
//! (`Renames`, shared by both readers), one state (`RenameFile`) and one function that moves it
//! (`Owner::step`). One rename runs at a time; each refusal stays with its note (`NoteOwner`).
//!
//! 1. **Checking.** The press saves the typed words. Then, on another thread, the files are
//!    checked (`ContentIndex::checked`: each file whose stamp differs from the index's is read
//!    again), the links are decided on the index that check made, and each file that changes
//!    gets its exact bytes after the rename (`FileRename::plan`). Last, the thread looks at the
//!    stamps once more (`ContentIndex::notes_moved`) and lets go of its index. The row says the
//!    check runs, and the DM goes on working.
//! 2. **Writes.** The first frame of the reader that pressed, after the check: the writes run
//!    only when nothing the plan depends on moved: no note file moved before the thread's last
//!    look, Splat wrote no World note since the check started (`Texts::writes`), and no draft
//!    holds unsaved words. Else the drafts are saved and the files are checked once more; a
//!    second miss refuses. The note must still be the one the DM saw (the file as the index on
//!    screen read it, or the saved words of its draft). Then the guarded writes of the planned
//!    bytes (`FileRename::write`): nothing is parsed or read for links on the frame.
//! 3. **Done or refused.** Done gives the rename to that reader, which keeps it as its result
//!    with its Undo. A refusal stays with its note, in both readers, until that note's next
//!    press.
//!
//! Not covered: a note that an outside change (a sync) gives a new link in the frame between
//! the thread's last look and the writes.
use super::*;
use crate::lookup::ContentIndex;
use crate::state_context::Waker;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;

/// Why a rename did not happen: a note changed while the files were checked, twice.
pub(crate) const MOVED: &str = "A note changed while the files were checked. Nothing was renamed.";

/// Why every other rename waits while one runs.
pub(crate) const BUSY: &str = "Another file rename is checking the files. Try again when it ends.";

/// Why this note's rename waits: its check runs.
pub(crate) const CHECKING: &str =
    "Splat checks the files before it renames. You can go on working.";

/// The app's file renames, shared by both readers (`Reader::use_texts_of`): a handle, whose
/// clones are the same owner.
#[derive(Clone, Default)]
pub(crate) struct Renames(Rc<RefCell<Owner>>);

#[derive(Default)]
struct Owner {
    state: RenameFile,
    /// A test's hold of the next check: the thread says when its plan is made, then waits to
    /// be let go before its last look (`Renames::hold_next_check`).
    #[cfg(any(test, feature = "test-support"))]
    hold: Option<Hold>,
    /// Each note's last refusal, until that note's next press.
    refused: HashMap<NoteOwner, String>,
}

/// Where the one rename is.
#[derive(Default)]
enum RenameFile {
    #[default]
    Idle,
    /// The files are checked and the plan made on another thread (see the module's words).
    Checking(Box<Checking>),
}

struct Checking {
    key: NoteOwner,
    /// The reader that pressed (`Held`'s number): its frame takes the answer and the result.
    reader: u64,
    campaign: Campaign,
    to: String,
    /// The hash of the note's file as the index on screen at the press read it.
    pressed: Option<u64>,
    /// The index on screen at the press, which a second check starts from.
    index: Arc<ContentIndex>,
    waker: Waker,
    /// 1 for the first check, 2 for the one after something moved.
    attempt: u8,
    /// `Texts::writes` when this check started.
    writes: u64,
    answer: mpsc::Receiver<Result<Checked, String>>,
}

/// What a check found.
enum Checked {
    /// The plan, made on files that did not move until the check's last look.
    Plan(RenamePlan),
    /// A note file moved during the check.
    Moved,
}

/// What moves a rename.
pub(crate) enum RenameMove<'a> {
    /// The DM pressed `Rename the file to <to>` on `item`, as `index` showed it, in the reader
    /// `reader`.
    Press {
        reader: u64,
        campaign: &'a Campaign,
        item: &'a Item,
        index: Arc<ContentIndex>,
        to: String,
        texts: &'a texts::Texts,
        /// Asks for the frame that takes the check's answer.
        waker: Waker,
    },
    /// A frame of the reader `reader`, with the campaign open now.
    Frame {
        reader: u64,
        campaign: Option<&'a Campaign>,
        texts: &'a texts::Texts,
        /// Another page holds unsaved words in a campaign note (the open session note).
        others_unsaved: bool,
    },
}

/// How a rename ended at a frame.
pub(crate) enum Ended {
    /// The files are written: the rename, for its result and its Undo, and the note's owner
    /// where its file is now.
    Written(Box<FileRename>, NoteOwner),
    /// It did not happen; its note's row says why (`Renames::refused`).
    Refused,
}

/// A test's hold of a check: the plan is made (`made`), and the last look waits for `go`.
#[cfg(any(test, feature = "test-support"))]
type Hold = (mpsc::Sender<()>, mpsc::Receiver<()>);
#[cfg(not(any(test, feature = "test-support")))]
type Hold = ();

/// The check on its own thread: the files check, the plan, and a last look at the stamps. The
/// thread lets go of its indexes before it answers.
fn start(
    campaign: Campaign,
    (from, to): (String, String),
    index: Arc<ContentIndex>,
    (waker, hold): (Waker, Option<Hold>),
) -> mpsc::Receiver<Result<Checked, String>> {
    let (tx, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let checked = index.checked().and_then(|fresh| {
            let plan = FileRename::plan(&campaign, (&from, &to), &fresh)?;
            #[cfg(any(test, feature = "test-support"))]
            if let Some((made, go)) = hold {
                let _ = made.send(());
                let _ = go.recv();
            }
            #[cfg(not(any(test, feature = "test-support")))]
            let () = hold.unwrap_or(());
            Ok(if fresh.notes_moved() {
                Checked::Moved
            } else {
                Checked::Plan(plan)
            })
        });
        drop(index);
        let _ = tx.send(checked);
        waker.request_repaint();
    });
    answer
}

impl Renames {
    /// The one move of a rename (see the module's words). How it ended, at the frame it ends.
    pub(crate) fn step(&self, by: RenameMove<'_>) -> Option<Ended> {
        self.0.borrow_mut().step(by)
    }

    /// Whether the rename of `key` is checking the files.
    pub(crate) fn checking(&self, key: &NoteOwner) -> bool {
        matches!(&self.0.borrow().state, RenameFile::Checking(checking) if checking.key == *key)
    }

    /// Whether a rename is checking the files.
    pub(crate) fn busy(&self) -> bool {
        matches!(self.0.borrow().state, RenameFile::Checking(_))
    }

    /// Only the reader that started the check can take its answer on a frame.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn busy_for(&self, reader: u64) -> bool {
        matches!(&self.0.borrow().state, RenameFile::Checking(checking) if checking.reader == reader)
    }

    /// Why the last rename of `key` did not happen.
    pub(crate) fn refused(&self, key: &NoteOwner) -> Option<String> {
        self.0.borrow().refused.get(key).cloned()
    }

    /// Hold the next check: the first receiver hears when its plan is made; the check's last
    /// look waits until the sender sends (or drops). A test's hold.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hold_next_check(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (made, made_heard) = mpsc::channel();
        let (go, go_heard) = mpsc::channel();
        self.0.borrow_mut().hold = Some((made, go_heard));
        (made_heard, go)
    }

    /// Block until the check in flight has its answer (its completion signal, never a clock),
    /// and hand it to the next frame. A test's wait. `false` when none was in flight.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn wait_for_check(&self) -> bool {
        let mut owner = self.0.borrow_mut();
        let RenameFile::Checking(checking) = &mut owner.state else {
            return false;
        };
        let (tx, ready) = mpsc::channel();
        if let Ok(answer) = checking.answer.recv() {
            let _ = tx.send(answer);
        }
        checking.answer = ready;
        true
    }
}

impl Owner {
    /// The test's hold for the check that starts now.
    fn take_hold(&mut self) -> Option<Hold> {
        #[cfg(any(test, feature = "test-support"))]
        return self.hold.take();
        #[cfg(not(any(test, feature = "test-support")))]
        None
    }

    fn step(&mut self, by: RenameMove<'_>) -> Option<Ended> {
        match (std::mem::take(&mut self.state), by) {
            // One rename at a time: every other rename's press is blocked while one runs.
            (checking @ RenameFile::Checking(_), RenameMove::Press { .. }) => {
                self.state = checking;
                None
            }
            (
                RenameFile::Idle,
                RenameMove::Press {
                    reader,
                    campaign,
                    item,
                    index,
                    to,
                    texts,
                    waker,
                },
            ) => {
                // World renames only a campaign's own note.
                let key = NoteOwner::of(item, campaign)?;
                self.refused.remove(&key);
                // Typed words go with the file: they are saved first, and then the file is the
                // bytes the note's text draft holds. So are the other notes' words, as their
                // links may change. The check below reads these saves.
                texts.save_now(campaign.id, item.entry.id);
                texts.save_pending();
                let answer = start(
                    campaign.clone(),
                    (item.entry.path.clone(), to.clone()),
                    Arc::clone(&index),
                    (waker.clone(), self.take_hold()),
                );
                self.state = RenameFile::Checking(Box::new(Checking {
                    key,
                    reader,
                    campaign: campaign.clone(),
                    to,
                    pressed: item.source_text(),
                    index,
                    waker,
                    attempt: 1,
                    writes: texts.writes(),
                    answer,
                }));
                None
            }
            (
                RenameFile::Checking(checking),
                RenameMove::Frame {
                    reader,
                    campaign: open,
                    texts,
                    others_unsaved,
                },
            ) => {
                if checking.reader != reader {
                    self.state = RenameFile::Checking(checking);
                    return None;
                }
                let checking = *checking;
                let answer = match checking.answer.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => {
                        self.state = RenameFile::Checking(Box::new(checking));
                        return None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Err("The check of the files stopped. Nothing was renamed.".to_owned())
                    }
                    Ok(answer) => answer,
                };
                let moved = |checked: &Checked| {
                    matches!(checked, Checked::Moved)
                        || texts.writes() != checking.writes
                        || others_unsaved
                        || !texts.unsaved(checking.key.campaign).is_empty()
                };
                let written = match answer {
                    Err(reason) => Err(reason),
                    // Something the plan depends on moved: the drafts are saved, and the files
                    // are checked once more.
                    Ok(checked) if moved(&checked) && checking.attempt == 1 => {
                        texts.save_pending();
                        let answer = start(
                            checking.campaign.clone(),
                            (checking.key.path.clone(), checking.to.clone()),
                            Arc::clone(&checking.index),
                            (checking.waker.clone(), self.take_hold()),
                        );
                        self.state = RenameFile::Checking(Box::new(Checking {
                            attempt: 2,
                            writes: texts.writes(),
                            answer,
                            ..checking
                        }));
                        return None;
                    }
                    Ok(checked) if moved(&checked) => Err(MOVED.to_owned()),
                    Ok(Checked::Moved) => Err(MOVED.to_owned()),
                    Ok(Checked::Plan(plan)) => (|| {
                        let open = open
                            .filter(|open| open.id == checking.key.campaign)
                            .ok_or_else(|| {
                                "Another campaign is open now. Nothing was renamed.".to_owned()
                            })?;
                        if checking.pressed != Some(crate::lookup::text_hash(plan.seen()))
                            && !texts.holds(open, checking.key.id, plan.seen())
                        {
                            return Err(format!(
                                "{} changed on disk. Nothing was renamed.",
                                plan.from
                            ));
                        }
                        FileRename::write(texts, open, plan)
                    })(),
                };
                Some(match written {
                    Ok(rename) => {
                        Ended::Written(Box::new(rename), checking.key.moved_to(&checking.to))
                    }
                    Err(reason) => {
                        self.refused.insert(checking.key, reason);
                        Ended::Refused
                    }
                })
            }
            (RenameFile::Idle, RenameMove::Frame { .. }) => None,
        }
    }
}
