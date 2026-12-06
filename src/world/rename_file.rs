//! `Rename the file to <name>.md`, from the press to its end (#1150): one state (`RenameFile`)
//! and one function that moves it (`RenameFile::step`).
//!
//! 1. **Checking.** The press saves the typed words. Then, on another thread, the files are
//!    checked (`ContentIndex::checked`: each file whose stamp differs from the index's is read
//!    again) and the links are decided on the index that check made (`FileRename::plan`). The
//!    row says so, and the DM goes on working.
//! 2. **Writes.** The first frame after the check: the note must still be the one the DM saw
//!    (the file as the index on screen read it, or the saved words of its draft), and then the
//!    guarded writes run (`FileRename::write`). This work grows with the linking notes, never
//!    with the campaign.
//! 3. **Done or refused.** Done gives the rename, which the reader keeps as its result with its
//!    Undo. A refusal stays on its note's row with its reason, until the next press.
use super::*;
use crate::lookup::ContentIndex;
use crate::state_context::Waker;
use std::sync::mpsc;

/// Where this reader's file rename is. One rename at a time.
#[derive(Default)]
pub(crate) enum RenameFile {
    #[default]
    Idle,
    /// The files are checked and the links decided on another thread (see the module's words).
    Checking {
        campaign: Uuid,
        note: Uuid,
        /// The hash of the note's file as the index on screen at the press read it.
        pressed: Option<u64>,
        plan: mpsc::Receiver<Result<RenamePlan, String>>,
    },
    /// The rename of `note` did not happen, and why. The next press ends it.
    Refused { note: Uuid, reason: String },
}

/// How a rename ended at a frame.
pub(crate) enum Ended {
    /// The files are written: the rename, for its result and its Undo.
    Written(FileRename),
    /// It did not happen; the row says why (`RenameFile::refused`).
    Refused,
}

/// What moves a rename.
pub(crate) enum RenameMove<'a> {
    /// The DM pressed `Rename the file to <to>` on `item`, as `index` showed it.
    Press {
        campaign: &'a Campaign,
        item: &'a Item,
        index: Arc<ContentIndex>,
        to: String,
        texts: &'a texts::Texts,
        /// Asks for the frame that takes the check's answer.
        waker: Waker,
    },
    /// A frame, with the campaign open now.
    Frame {
        campaign: Option<&'a Campaign>,
        texts: &'a texts::Texts,
    },
}

impl RenameFile {
    /// The one move of a rename (see the module's words). How it ended, at the frame it ends.
    pub(crate) fn step(&mut self, by: RenameMove<'_>) -> Option<Ended> {
        match (std::mem::take(self), by) {
            // One rename at a time: the row offers no press while one is checked.
            (checking @ Self::Checking { .. }, RenameMove::Press { .. }) => {
                *self = checking;
                None
            }
            (
                Self::Idle | Self::Refused { .. },
                RenameMove::Press {
                    campaign,
                    item,
                    index,
                    to,
                    texts,
                    waker,
                },
            ) => {
                // Typed words go with the file: they are saved first, and then the file is the
                // bytes the note's text draft holds. So are the other notes' words, as their
                // links may change. The check below reads these saves.
                texts.save_now(campaign.id, item.entry.id);
                texts.save_pending();
                let (tx, plan) = mpsc::channel();
                let owner = campaign.clone();
                let from = item.entry.path.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(
                        index
                            .checked()
                            .and_then(|fresh| FileRename::plan(&owner, (&from, &to), fresh)),
                    );
                    waker.request_repaint();
                });
                *self = Self::Checking {
                    campaign: campaign.id,
                    note: item.entry.id,
                    pressed: item.source_text(),
                    plan,
                };
                None
            }
            (
                Self::Checking {
                    campaign,
                    note,
                    pressed,
                    plan,
                },
                RenameMove::Frame {
                    campaign: open,
                    texts,
                },
            ) => {
                let written = match plan.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => {
                        *self = Self::Checking {
                            campaign,
                            note,
                            pressed,
                            plan,
                        };
                        return None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Err("The check of the files stopped. Nothing was renamed.".to_owned())
                    }
                    Ok(plan) => plan.and_then(|plan| {
                        let open = open.filter(|open| open.id == campaign).ok_or_else(|| {
                            "Another campaign is open now. Nothing was renamed.".to_owned()
                        })?;
                        if pressed != Some(crate::lookup::text_hash(plan.seen()))
                            && !texts.holds(open, note, plan.seen())
                        {
                            return Err(format!(
                                "{} changed on disk. Nothing was renamed.",
                                plan.from
                            ));
                        }
                        FileRename::write(texts, open, plan)
                    }),
                };
                Some(match written {
                    Ok(rename) => Ended::Written(rename),
                    Err(reason) => {
                        *self = Self::Refused { note, reason };
                        Ended::Refused
                    }
                })
            }
            (state @ (Self::Idle | Self::Refused { .. }), RenameMove::Frame { .. }) => {
                *self = state;
                None
            }
        }
    }

    /// Whether the rename of `note` is checking the files.
    pub(crate) fn checking(&self, note: Uuid) -> bool {
        matches!(self, Self::Checking { note: checked, .. } if *checked == note)
    }

    /// Why the last rename of `note` did not happen.
    pub(crate) fn refused(&self, note: Uuid) -> Option<&str> {
        match self {
            Self::Refused {
                note: refused,
                reason,
            } if *refused == note => Some(reason),
            _ => None,
        }
    }

    /// Block until the check in flight has its answer (its completion signal, never a clock),
    /// and hand it to the next frame. A test's wait. `false` when none was in flight.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn wait_for_check(&mut self) -> bool {
        let Self::Checking { plan, .. } = self else {
            return false;
        };
        let (tx, ready) = mpsc::channel();
        if let Ok(answer) = plan.recv() {
            let _ = tx.send(answer);
        }
        *plan = ready;
        true
    }
}
