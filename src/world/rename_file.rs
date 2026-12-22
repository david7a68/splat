//! `Rename the file to <name>.md`, from the press to its end (#1150): one owner for the app
use super::*;
use crate::lookup::ContentIndex;
use crate::state_context::Waker;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;

pub(crate) const MOVED: &str = "A note changed while the files were checked. Nothing was renamed.";

pub(crate) const BUSY: &str = "Another file rename is checking the files. Try again when it ends.";

pub(crate) const CHECKING: &str =
    "Splat checks the files before it renames. You can go on working.";

#[derive(Clone, Default)]
pub(crate) struct Renames(Rc<RefCell<Owner>>);

#[derive(Default)]
struct Owner {
    state: RenameFile,
    #[cfg(any(test, feature = "test-support"))]
    hold: Option<Hold>,
    refused: HashMap<NoteOwner, String>,
}

#[derive(Default)]
enum RenameFile {
    #[default]
    Idle,
    Checking(Box<Checking>),
}

struct Checking {
    key: NoteOwner,
    reader: u64,
    campaign: Campaign,
    to: String,
    pressed: Option<u64>,
    index: Arc<ContentIndex>,
    waker: Waker,
    attempt: u8,
    writes: u64,
    answer: mpsc::Receiver<Result<Checked, String>>,
}

enum Checked {
    Plan(RenamePlan),
    Moved,
}

pub(crate) enum RenameMove<'a> {
    Press {
        reader: u64,
        campaign: &'a Campaign,
        item: &'a Item,
        index: Arc<ContentIndex>,
        to: String,
        texts: &'a texts::Texts,
        waker: Waker,
    },
    Frame {
        reader: u64,
        campaign: Option<&'a Campaign>,
        texts: &'a texts::Texts,
        others_unsaved: bool,
    },
}

pub(crate) enum Ended {
    Written(Box<FileRename>, NoteOwner),
    Refused,
}

#[cfg(any(test, feature = "test-support"))]
type Hold = (mpsc::Sender<()>, mpsc::Receiver<()>);
#[cfg(not(any(test, feature = "test-support")))]
type Hold = ();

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
    pub(crate) fn step(&self, by: RenameMove<'_>) -> Option<Ended> {
        self.0.borrow_mut().step(by)
    }

    pub(crate) fn checking(&self, key: &NoteOwner) -> bool {
        matches!(&self.0.borrow().state, RenameFile::Checking(checking) if checking.key == *key)
    }

    pub(crate) fn busy(&self) -> bool {
        matches!(self.0.borrow().state, RenameFile::Checking(_))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn busy_for(&self, reader: u64) -> bool {
        matches!(&self.0.borrow().state, RenameFile::Checking(checking) if checking.reader == reader)
    }

    pub(crate) fn refused(&self, key: &NoteOwner) -> Option<String> {
        self.0.borrow().refused.get(key).cloned()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hold_next_check(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (made, made_heard) = mpsc::channel();
        let (go, go_heard) = mpsc::channel();
        self.0.borrow_mut().hold = Some((made, go_heard));
        (made_heard, go)
    }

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
    fn take_hold(&mut self) -> Option<Hold> {
        #[cfg(any(test, feature = "test-support"))]
        return self.hold.take();
        #[cfg(not(any(test, feature = "test-support")))]
        None
    }

    fn step(&mut self, by: RenameMove<'_>) -> Option<Ended> {
        match (std::mem::take(&mut self.state), by) {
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
                let key = NoteOwner::of(item, campaign)?;
                self.refused.remove(&key);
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
                            return Err(batch::Refusal::Changed.words(Path::new(&plan.from)));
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
