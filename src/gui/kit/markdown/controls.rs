//! A document's controls (its links, figures, task boxes and roll tables) through changes of
//! its words, and every state kept for one. Inside one preparation of the words a control is
//! its source byte (`parse::Control`). Across a new preparation, `Controls::carry` is the one
//! function that says which control of the new words is which of the old. A control is the same
//! one only when both hold:
//!
//! - its place is certain: the change left its own bytes whole, on one side of the change that
//!   no equal text around the change can move to its other side, and no other old control comes
//!   to the same place;
//! - what it acts on is the same (`Act`): a link's resolved target, a figure's file, a task
//!   box's line without its mark, a roll table's marker and rows.
//!
//! Any other old control is gone, and so is all its state (its keyboard, its pending roll, its
//! result). A change of the context only (a new link index, new art) keeps the words, so every
//! control keeps its place, and keeps its state while it acts on the same thing.
use super::parse::{Block, Control, Spans};
use gpui::{App, FocusHandle, SharedString};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

/// A control's identity in its document, kept through changes of the words while the control
/// is the same one (`Controls::carry`). Its element ids and its focus are kept under it, so they
/// follow the control, not a count of blocks or controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct ControlId(u64);

impl ControlId {
    /// No control's: never made by `Controls::carry`, which starts at 1.
    pub const UNKNOWN: Self = Self(0);
}

impl std::fmt::Display for ControlId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What a control acts on, made once with its preparation: its kind and a link's resolved
/// target, a figure's file, a task box's line without its mark, or a roll table's marker and
/// rows. A control keeps its state only while its act is the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Act(u64);

impl Act {
    fn of(kind: &str, what: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        kind.hash(&mut hasher);
        what.hash(&mut hasher);
        Self(hasher.finish())
    }

    /// The number a roll table's kept state is keyed by beside its place
    /// (`roll_table::Reader::table`).
    pub fn number(self) -> u64 {
        self.0
    }
}

/// What a change of the words did: the bytes before `prefix` and from `old_end` on (in the old
/// words) are the same bytes in the new words. A change that only inserts or only removes
/// bytes can be placed anywhere in `slide`: any place there gives the same new words.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Change {
    prefix: usize,
    old_end: usize,
    /// How many bytes longer the new words are.
    delta: isize,
    /// Where a pure insertion or removal can start, in the old words; none for a rewrite and
    /// for the same words.
    slide: Option<Range<usize>>,
}

impl Change {
    /// No change of the words: a new context only (a new link index, new art).
    pub fn none() -> Self {
        Self::between("", "")
    }

    /// The change from `old` to `new`, from their common start and end: O(the words), once
    /// for each new preparation.
    pub fn between(old: &str, new: &str) -> Self {
        let (old, new) = (old.as_bytes(), new.as_bytes());
        if old == new {
            return Self {
                prefix: old.len(),
                old_end: old.len(),
                delta: 0,
                slide: None,
            };
        }
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let shorter = old.len().min(new.len());
        let delta = new.len() as isize - old.len() as isize;
        // Only an insertion or only a removal: the old (or new) words are a start and an end
        // of the other, which can meet anywhere from where the common end may begin to where
        // the common start ends.
        let slide = (prefix + suffix >= shorter).then(|| shorter - suffix.min(shorter)..prefix);
        let suffix = suffix.min(shorter - prefix);
        Self {
            prefix,
            old_end: old.len() - suffix,
            delta,
            slide,
        }
    }

    /// Where the old words' bytes `span` are in the new words, when the change certainly left
    /// all of them as they were; none when it touched any of them, or when an insertion or a
    /// removal that could lie on either side of them (equal text around the change) makes
    /// their place uncertain.
    fn carry(&self, span: &Range<usize>) -> Option<Range<usize>> {
        let shifted = || {
            let by = |at: usize| (at as isize + self.delta) as usize;
            by(span.start)..by(span.end)
        };
        match &self.slide {
            // Every place the change can lie at must agree: after the span (it stays) or
            // before it (it moves).
            Some(slide) => {
                let removed = (-self.delta).max(0) as usize;
                if span.end <= slide.start {
                    Some(span.clone())
                } else if slide.end + removed <= span.start {
                    Some(shifted())
                } else {
                    None
                }
            }
            None if span.end <= self.prefix => Some(span.clone()),
            None if span.start >= self.old_end => Some(shifted()),
            None => None,
        }
    }
}

/// A press on a task box as it was painted: the box's identity and the state it was drawn in.
/// Made only where a box is painted (`Draw::task_box`); read only by `Controls::task`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TaskPress {
    id: ControlId,
    painted: bool,
}

impl TaskPress {
    /// The box `id`, painted done (`true`) or open.
    pub fn painted(id: ControlId, painted: bool) -> Self {
        Self { id, painted }
    }
}

/// What the view keeps for a control of the current preparation, made once with it: its
/// identity, its act and (a task box's) its name.
#[derive(Clone, Debug)]
pub(super) struct Known {
    pub id: ControlId,
    pub act: Act,
    /// A task box's name, for a screen reader and the harness (`task_name`).
    pub name: Option<SharedString>,
}

/// A control of the current preparation: its source bytes, its block and what it acts on.
#[derive(Clone, Debug)]
struct Placed {
    control: Control,
    span: Range<usize>,
    block: usize,
    act: Act,
    /// It is a roll table's: its result and pending roll are kept in the state context by its
    /// source byte and act, and move with it.
    table: bool,
}

/// A roll table's state moves from its old control to its new one, or is cleared (none). Each
/// side is the table's source byte and its act (`roll_table::Reader::table`).
pub(super) type TableMove = ((usize, Act), Option<(usize, Act)>);

/// The current preparation's controls and their state: one owner, made again only by `carry`.
#[derive(Default)]
pub(super) struct Controls {
    next: u64,
    known: Rc<HashMap<Control, Known>>,
    placed: HashMap<ControlId, Placed>,
    /// Each control's focus handle, made the first time it is asked for. (A roll table's typed
    /// roll, result and pending roll outlive the view: they are in the state context, keyed by
    /// the table's control and act, and `carry` moves them.)
    focus: HashMap<ControlId, FocusHandle>,
}

impl Controls {
    /// THE one move of control state through a new preparation. `change` is what happened to
    /// the words since the last one (none: other words altogether, as another note); `blocks`
    /// and `spans` are the new preparation. An old control whose place is certain and whose
    /// act is the same keeps its identity and all its state; every other old control is gone
    /// with its state. `roll` moves the roll tables' state in the state context: each from its
    /// old control to its new one, or cleared. Other words altogether (another document) move
    /// none: that state is the other document's, kept for it in the state context. No outcome
    /// depends on the order of a hash map.
    pub fn carry(
        &mut self,
        change: Option<&Change>,
        blocks: &[Block],
        spans: &Spans,
        roll: impl FnOnce(Vec<TableMove>),
    ) {
        let at = self.places(change);
        let mut known = HashMap::new();
        let mut placed = HashMap::new();
        for (block, control, act, name, table) in controls_of(blocks) {
            let same = match at.get(&control.source().0).map(Vec::as_slice) {
                Some([old]) if self.placed[old].act == act => Some(*old),
                _ => None,
            };
            let id = same.unwrap_or_else(|| {
                self.next += 1;
                ControlId(self.next)
            });
            known.insert(control, Known { id, act, name });
            placed.insert(
                id,
                Placed {
                    control,
                    span: spans.span(control),
                    block,
                    act,
                    table,
                },
            );
        }
        let mut old: Vec<_> = std::mem::replace(&mut self.placed, placed)
            .into_iter()
            .collect();
        old.sort_by_key(|(id, _)| *id);
        let mut moves = Vec::new();
        for (id, old) in old {
            let new = self.placed.get(&id);
            if new.is_none() {
                self.focus.remove(&id);
            }
            let from = (old.control.source().0, old.act);
            let to = new.map(|new| (new.control.source().0, new.act));
            if old.table && to != Some(from) {
                moves.push((from, to));
            }
        }
        if change.is_some() && !moves.is_empty() {
            roll(moves);
        }
        self.known = Rc::new(known);
    }

    /// Each old control at its certain place in the new words (`change`; none: other words
    /// altogether, where no control is certain). Two old controls that come to one place are
    /// both uncertain: `carry` keeps neither.
    fn places(&self, change: Option<&Change>) -> BTreeMap<usize, Vec<ControlId>> {
        let mut at: BTreeMap<usize, Vec<ControlId>> = BTreeMap::new();
        if let Some(change) = change {
            for (id, placed) in &self.placed {
                if let Some(span) = change.carry(&placed.span) {
                    at.entry(span.start).or_default().push(*id);
                }
            }
        }
        at
    }

    /// Where each of the controls `ids` starts in the new words after `change`, by the rule
    /// `carry` keeps a control by: only one certainly placed there. A preparation reads it
    /// before the parse (a callout's fold state, `parse::Inputs::folds`); `carry` then gives
    /// the control at that place the same id, as its act is its own bytes.
    pub fn moved(
        &self,
        change: Option<&Change>,
        ids: impl Iterator<Item = ControlId>,
    ) -> HashMap<usize, ControlId> {
        let ids: std::collections::HashSet<ControlId> = ids.collect();
        if ids.is_empty() {
            return HashMap::new();
        }
        self.places(change)
            .into_iter()
            .filter_map(|(at, old)| match old.as_slice() {
                [id] if ids.contains(id) => Some((at, *id)),
                _ => None,
            })
            .collect()
    }

    /// What the view keeps for each control of the current preparation.
    pub fn known(&self) -> Rc<HashMap<Control, Known>> {
        self.known.clone()
    }

    /// The block a control is in, in the current preparation.
    pub fn block(&self, id: ControlId) -> Option<usize> {
        self.placed.get(&id).map(|placed| placed.block)
    }

    /// THE question "is this still the same item?": the control `id` is in the current
    /// preparation when its place is certain and it acts on the same thing as when the caller
    /// kept `id` (see the module). None: the item is not certainly the same one.
    pub fn control(&self, id: ControlId) -> Option<Control> {
        self.placed.get(&id).map(|placed| placed.control)
    }

    /// THE rule for a pressed task box (the Reader's and the note editor's): it acts only when
    /// its control is still the same item (`control`) and is in `blocks` in the state it was
    /// painted in. Then its `[` byte now, and the state the DM saw.
    pub fn task(&self, press: TaskPress, blocks: &[Block]) -> Option<super::TaskAct> {
        let control = self.control(press.id)?;
        let Some(Block::Paragraph(paragraph)) = blocks.get(self.block(press.id)?) else {
            return None;
        };
        (paragraph.task_source == Some(control) && paragraph.task == Some(press.painted)).then(
            || super::TaskAct {
                at: control.source().0,
                done: press.painted,
            },
        )
    }

    /// The control's focus handle, made the first time it is asked for: a Tab stop.
    pub fn focus(&mut self, id: ControlId, cx: &mut App) -> FocusHandle {
        self.focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }
}

/// Every control of `blocks`, in order: its block, what it acts on, its name (a task box's) and
/// whether it is a roll table's.
fn controls_of(
    blocks: &[Block],
) -> impl Iterator<Item = (usize, Control, Act, Option<SharedString>, bool)> + '_ {
    type Item = (usize, Control, Act, Option<SharedString>, bool);
    blocks
        .iter()
        .enumerate()
        .flat_map(|(at, block)| -> Box<dyn Iterator<Item = Item> + '_> {
            match block {
                Block::Paragraph(paragraph) => Box::new(
                    paragraph
                        .links
                        .iter()
                        .map(move |link| {
                            let act = Act::of("link", format!("{:?}", link.target));
                            (at, link.control, act, None, false)
                        })
                        .chain(paragraph.fold.as_ref().map(|fold| {
                            // Its own bytes are its marker, sign and all: a control kept is the
                            // same callout, folded the same way as written.
                            (at, fold.control, Act::of("fold", ()), None, false)
                        }))
                        .chain(paragraph.task_source.map(|control| {
                            let words = &paragraph.words.text;
                            let done = paragraph.task.unwrap_or_default();
                            let name = super::task_name(done, words);
                            (
                                at,
                                control,
                                Act::of("task", words),
                                Some(name.into()),
                                false,
                            )
                        })),
                ),
                Block::Embed(embed) => {
                    // The same embed while it shows the same note, or the same warning.
                    let shows = match &embed.shown {
                        super::parse::Embedded::Note { id, .. } => id.to_string(),
                        super::parse::Embedded::Fault(words) => words.clone(),
                    };
                    let act = Act::of("embed", shows);
                    Box::new(std::iter::once((at, embed.control, act, None, false)))
                }
                Block::Figures(figures, _) => Box::new(figures.iter().map(move |figure| {
                    let act = Act::of("figure", &figure.path);
                    (at, figure.control, act, None, false)
                })),
                Block::Table(table) => Box::new(
                    table
                        .control
                        .map(|control| {
                            let act = Act::of("table", (&table.rows, format!("{:?}", table.rolls)));
                            (at, control, act, None, true)
                        })
                        .into_iter(),
                ),
                _ => Box::new(std::iter::empty()),
            }
        })
}

#[cfg(test)]
mod tests {
    use super::{Change, ControlId, Controls, TableMove};
    use crate::gui::kit::markdown::parse::{self, Control};
    use std::path::PathBuf;

    /// Where a control of `old` at `span` is in `new`.
    fn carried(
        old: &str,
        new: &str,
        span: std::ops::Range<usize>,
    ) -> Option<std::ops::Range<usize>> {
        Change::between(old, new).carry(&span)
    }

    #[test]
    fn a_control_follows_the_change_when_its_own_bytes_stay() {
        let old = "[[A]] [[B]]";
        let (a, b) = (0..5, 6..11);
        // Words before both: both move.
        let new = "Walk to [[A]] [[B]]";
        assert_eq!(carried(old, new, a.clone()), Some(8..13));
        assert_eq!(carried(old, new, b.clone()), Some(14..19));
        // A link like them added before both: the common `[[` could hold either side of the
        // change, so A's place is uncertain; B is past every place the change can lie at.
        let new = "[[C]] [[A]] [[B]]";
        assert_eq!(carried(old, new, a.clone()), None);
        assert_eq!(carried(old, new, b.clone()), Some(12..17));
        // A link like them added after both: A stays; the common `]]` could hold either side of
        // the change, so B's place is uncertain. Words added after both move neither.
        let new = "[[A]] [[B]] [[C]]";
        assert_eq!(carried(old, new, a.clone()), Some(a.clone()));
        assert_eq!(carried(old, new, b.clone()), None);
        let new = "[[A]] [[B]] at dusk";
        assert_eq!(carried(old, new, b.clone()), Some(b.clone()));
        // B rewritten: B is gone, A stays.
        let new = "[[A]] [[D]]";
        assert_eq!(carried(old, new, a.clone()), Some(a.clone()));
        assert_eq!(carried(old, new, b.clone()), None);
        // A removed: B moves back.
        let new = " [[B]]";
        assert_eq!(carried(old, new, a), None);
        assert_eq!(carried(old, new, b), Some(1..6));
        // A task box's own write: its `[` stays.
        assert_eq!(carried("- [ ] Gate", "- [x] Gate", 2..3), Some(2..3));
        // The same words: everything stays.
        assert_eq!(carried(old, old, 6..11), Some(6..11));
        assert_eq!(Change::none().carry(&(6..11)), Some(6..11));
        // A third equal link at the start, in the middle or at the end (the same new bytes):
        // the change can lie at every place among them, so neither old link is certainly itself.
        let (old, new) = ("[[A]] [[A]]", "[[A]] [[A]] [[A]]");
        assert_eq!(carried(old, new, 0..5), None);
        assert_eq!(carried(old, new, 6..11), None);
    }

    /// One document's controls through changes of its words, and the roll tables' moves of
    /// the last change.
    struct Doc {
        controls: Controls,
        moves: Vec<TableMove>,
    }

    impl Doc {
        fn new(source: &str, art: &dyn Fn(&str) -> Option<PathBuf>) -> Self {
            let mut doc = Self {
                controls: Controls::default(),
                moves: Vec::new(),
            };
            let prepared = prepare(source, art);
            doc.controls
                .carry(None, &prepared.blocks, &prepared.spans, |_| {});
            doc
        }

        /// The identity of the control at source byte `at`.
        fn id(&self, at: usize) -> ControlId {
            self.controls
                .known()
                .iter()
                .find(|(control, _)| control.source().0 == at)
                .map(|(_, known)| known.id)
                .unwrap_or_else(|| panic!("a control at byte {at}"))
        }

        /// The words change from `old` to `new`.
        fn change(&mut self, old: &str, new: &str, art: &dyn Fn(&str) -> Option<PathBuf>) {
            let prepared = prepare(new, art);
            let change = if old == new {
                Change::none()
            } else {
                Change::between(old, new)
            };
            let mut moves = Vec::new();
            self.controls
                .carry(Some(&change), &prepared.blocks, &prepared.spans, |m| {
                    moves = m
                });
            self.moves = moves;
        }

        /// The name of the control at source byte `at`, made with its preparation.
        fn name(&self, at: usize) -> Option<String> {
            let id = self.id(at);
            let known = self.controls.known();
            let known = known.values().find(|known| known.id == id)?;
            known.name.as_ref().map(|name| name.to_string())
        }

        /// Where the control `id` is now, by its source byte; none when it is gone.
        fn at(&self, id: ControlId) -> Option<usize> {
            self.controls
                .control(id)
                .map(|control: Control| control.source().0)
        }
    }

    fn prepare(source: &str, art: &dyn Fn(&str) -> Option<PathBuf>) -> parse::PreparedBlocks {
        parse::prepare(
            source,
            &parse::Inputs {
                mode: parse::Mode::Reader,
                index: None,
                from: None,
                art,
                managed: None,
                sections: None,
                folds: &crate::gui::kit::markdown::parse::as_written,
                embeds: None,
                source: parse::Source::Tracked,
            },
        )
    }

    const NO_ART: &dyn Fn(&str) -> Option<PathBuf> = &|_| None;

    /// A control keeps its identity only while its place is certain AND it acts on the same
    /// thing; else every state of it goes.
    #[test]
    fn a_control_is_the_same_only_at_a_certain_place_with_the_same_act() {
        // A task inserted above a focused task: the common `- [ ] ` cannot say which box is
        // which, so the old box is gone, and no box keeps its state.
        let old = "- [ ] Shut gate\n";
        let mut doc = Doc::new(old, NO_ART);
        let gate = doc.id(2);
        assert_eq!(doc.name(2).as_deref(), Some("Open task: Shut gate"));
        // A line that starts with a long pasted address: its name is cut in it, at a character.
        let long = format!("- [ ] https://example.com/{}\n", "é".repeat(80));
        let name = Doc::new(&long, NO_ART).name(2).unwrap();
        assert_eq!(
            name.chars().count(),
            "Open task: ".len() + 48 + 1,
            "a long first word is cut: {name}"
        );
        let new = "- [ ] Pay toll\n- [ ] Shut gate\n";
        doc.change(old, new, NO_ART);
        assert_eq!(doc.at(gate), None, "a task above: the box is not certain");
        // The first of two task lines deleted: neither old box is certainly the one left.
        let old = "- [ ] Pay toll\n- [ ] Shut gate\n";
        let mut doc = Doc::new(old, NO_ART);
        let (toll, gate) = (doc.id(2), doc.id(17));
        doc.change(old, "- [ ] Shut gate\n", NO_ART);
        assert_eq!((doc.at(toll), doc.at(gate)), (None, None));
        // A box's own tick keeps it: the words of its line without the mark are the same.
        let mut doc = Doc::new(old, NO_ART);
        let gate = doc.id(17);
        doc.change(old, "- [ ] Pay toll\n- [x] Shut gate\n", NO_ART);
        assert_eq!(doc.at(gate), Some(17), "its own tick");
        // Words added at the end of the box's line: its place is certain, its act is not.
        doc.change(
            "- [ ] Pay toll\n- [x] Shut gate\n",
            "- [ ] Pay toll\n- [x] Shut gate now\n",
            NO_ART,
        );
        assert_eq!(doc.at(gate), None, "a rewritten line");
        // A reference link whose definition changes elsewhere: its bytes are whole, its target
        // is not the same.
        let old = "See [the ford][f].\n\n[f]: https://a.example/ford\n";
        let mut doc = Doc::new(old, NO_ART);
        let ford = doc.id(4);
        let new = "See [the ford][f].\n\n[f]: https://a.example/mill\n";
        doc.change(old, new, NO_ART);
        assert_eq!(doc.at(ford), None, "a changed reference definition");
        // New art turns a link into a figure at the same byte: another kind of control.
        let old = "[map](https://a/map.png)\n";
        let mut doc = Doc::new(old, NO_ART);
        let map = doc.id(0);
        let art: &dyn Fn(&str) -> Option<PathBuf> =
            &|url| (url == "https://a/map.png").then(|| PathBuf::from("map.png"));
        doc.change(old, old, art);
        assert_eq!(doc.at(map), None, "a link that became a figure");
        // A new context that changes nothing a control acts on keeps every control.
        let old = "[A](https://a.example) and [B](https://b.example)\n";
        let mut doc = Doc::new(old, NO_ART);
        let (a, b) = (doc.id(0), doc.id(27));
        doc.change(old, old, NO_ART);
        assert_eq!((doc.at(a), doc.at(b)), (Some(0), Some(27)));
        // A roll table under new words above: it moves with its act; a rewritten one goes.
        let table = "<!-- splat:rolls key=toll dice=1d2 -->\n\n| d2 | Toll |\n| --- | --- |\n| 1 | A copper |\n| 2 | A silver |\n";
        let mut doc = Doc::new(table, NO_ART);
        let at = doc.controls.known().keys().next().unwrap().source().0;
        let toll = doc.id(at);
        let above = format!("Words.\n\n{table}");
        doc.change(table, &above, NO_ART);
        assert_eq!(doc.at(toll), Some(at + 8));
        let [((from, act), Some((to, same)))] = doc.moves[..] else {
            panic!("one move: {:?}", doc.moves);
        };
        assert_eq!((from, to, act), (at, at + 8, same));
        let rewritten = above.replace("A silver", "A gold");
        doc.change(&above, &rewritten, NO_ART);
        assert_eq!(doc.at(toll), None);
        assert!(
            matches!(doc.moves[..], [(_, None)]),
            "the rewritten table's state is cleared: {:?}",
            doc.moves
        );
    }
}
