//! A text that holds many items, as pieces: the words before the first item, then each item and
//! the words after it.
//!
//! An edit gives one item a new piece, and a removal hides an item where it was. No piece is
//! changed in place, so an Undo only keeps the old piece and puts it back. Because an item is
//! found by its id and not by its offset, one item's Undo works after later edits of the others.
use std::{collections::HashMap, sync::Arc};

/// What the text holds many of.
pub trait Item {
    fn id(&self) -> &str;
}

/// One item, and the words that spell it in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece<T> {
    pub item: T,
    pub words: Arc<str>,
}

impl<T: Item> Item for Piece<T> {
    fn id(&self) -> &str {
        self.item.id()
    }
}

/// The text between two items, with the items removed from there.
#[derive(Clone, Debug)]
struct Gap<T> {
    words: String,
    hidden: Vec<Hidden<T>>,
}

#[derive(Clone, Debug)]
struct Hidden<T> {
    piece: Piece<T>,
    /// The words after it, which stay in the text.
    after: String,
    line: Line,
}

/// The blank line that comes back with a hidden item.
#[derive(Clone, Copy, Debug)]
enum Line {
    None,
    /// It took one from the words before it, so its neighbours keep one between them.
    Before,
    /// It was kept through a new read: the words around it are the file's, and the line that
    /// parts it from the next item comes only when it does.
    After,
}

impl<T> Gap<T> {
    fn new(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            hidden: Vec::new(),
        }
    }

    /// The words at the end of the gap, where an item that comes next joins it.
    fn before_end(&mut self) -> &mut String {
        match self.hidden.last_mut() {
            Some(last) => &mut last.after,
            None => &mut self.words,
        }
    }

    fn text(&self) -> String {
        let after = self.hidden.iter().map(|gone| gone.after.as_str());
        std::iter::once(self.words.as_str()).chain(after).collect()
    }
}

#[derive(Clone, Debug)]
pub struct Pieces<T> {
    items: Vec<Piece<T>>,
    /// The words before the first item, then those after each: always one more than the items.
    gaps: Vec<Gap<T>>,
}

impl<T: Item + Clone> Pieces<T> {
    pub fn new(before: impl Into<String>) -> Self {
        Self {
            items: Vec::new(),
            gaps: vec![Gap::new(before)],
        }
    }

    /// The next item of a text being read, with the words after it.
    pub fn push(&mut self, piece: Piece<T>, after: impl Into<String>) {
        self.items.push(piece);
        self.gaps.push(Gap::new(after));
    }

    pub fn items(&self) -> &[Piece<T>] {
        &self.items
    }

    /// The whole text. `write` spells one item.
    pub fn text(&self, mut write: impl FnMut(&mut String, usize, &Piece<T>)) -> String {
        let mut text = self.gaps[0].text();
        for (at, piece) in self.items.iter().enumerate() {
            write(&mut text, at, piece);
            text.push_str(&self.gaps[at + 1].text());
        }
        text
    }

    /// Give the item at `at` another piece: an edit, or an Undo that puts the old one back.
    pub fn set(&mut self, at: usize, piece: Piece<T>) {
        self.items[at] = piece;
    }

    /// A new item, with a blank line between it and its neighbour.
    pub fn insert(&mut self, at: usize, piece: Piece<T>) {
        self.items.insert(at, piece);
        self.gaps.insert(at.max(1), Gap::new("\n"));
    }

    /// Take back an item that `insert` added, with its blank line.
    pub fn take_back(&mut self, at: usize) {
        self.items.remove(at);
        let mut after = self.gaps.remove(at + 1);
        let gap = &mut self.gaps[at];
        let before = gap.before_end();
        if before == "\n" || before.ends_with("\n\n") {
            before.pop();
        } else if after.words.starts_with('\n') {
            after.words.remove(0);
        }
        before.push_str(&after.words);
        gap.hidden.extend(after.hidden);
    }

    /// Move an item. The words between the items stay where they are.
    pub fn place(&mut self, from: usize, to: usize) {
        let piece = self.items.remove(from);
        self.items.insert(to, piece);
    }

    /// Remove an item from the text, and keep its place for `show`.
    pub fn hide(&mut self, at: usize) {
        let piece = self.items.remove(at);
        let after = self.gaps.remove(at + 1);
        let gap = &mut self.gaps[at];
        let before = gap.before_end();
        let line = if (before == "\n" || before.ends_with("\n\n")) && after.words.starts_with('\n')
        {
            before.pop();
            Line::Before
        } else {
            Line::None
        };
        gap.hidden.push(Hidden {
            piece,
            after: after.words,
            line,
        });
        gap.hidden.extend(after.hidden);
    }

    /// Put a hidden item back where it was: its place among the items.
    pub fn show(&mut self, id: &str) -> Option<usize> {
        let (at, hidden) = self.gaps.iter().enumerate().find_map(|(at, gap)| {
            let hidden = gap.hidden.iter().position(|h| h.piece.item.id() == id)?;
            Some((at, hidden))
        })?;
        let later = self.gaps[at].hidden.split_off(hidden + 1);
        let mut gone = self.gaps[at].hidden.pop()?;
        match gone.line {
            Line::None => {}
            Line::Before => self.gaps[at].before_end().push('\n'),
            Line::After => gone.after.insert(0, '\n'),
        }
        self.items.insert(at, gone.piece);
        self.gaps.insert(
            at + 1,
            Gap {
                words: gone.after,
                hidden: later,
            },
        );
        Some(at)
    }

    /// This text was read in place of `old`. The items hidden in `old` keep their places. Where
    /// the words around one changed, it comes after them, and those words stay as they are.
    pub fn keep_hidden(&mut self, old: Self) {
        let places: HashMap<String, usize> = self
            .items
            .iter()
            .enumerate()
            .map(|(at, piece)| (piece.item.id().to_owned(), at + 1))
            .collect();
        let mut place = 0;
        for (at, mut gap) in old.gaps.into_iter().enumerate() {
            if at > 0 {
                let before = old.items[at - 1].item.id();
                place = places.get(before).copied().unwrap_or(place);
            }
            if gap.hidden.is_empty() {
                continue;
            }
            let came_back = |gone: &Hidden<T>| places.contains_key(gone.piece.item.id());
            let now = &mut self.gaps[place];
            if now.hidden.is_empty() && now.words == gap.text() && !gap.hidden.iter().any(came_back)
            {
                *now = gap;
                continue;
            }
            gap.hidden.retain(|gone| !came_back(gone));
            now.hidden.extend(gap.hidden.into_iter().map(|gone| Hidden {
                after: String::new(),
                line: Line::After,
                ..gone
            }));
        }
    }
}
