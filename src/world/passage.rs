//! A place in a note that the DM jumps to. A caret or a scroll is not a jump.
use super::lines::SourceLine;
use crate::note_draft::headings::{Kind, LinkHeading, block_id_start};
use crate::note_editor::history::Snapshot;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Passage {
    Heading(String),
    Match {
        bytes: Range<usize>,
        stamp: u64,
        line: usize,
        column: usize,
    },
    Excerpt(SourceLine, Option<String>),
    Section {
        index: usize,
        words: String,
    },
}

impl Passage {
    pub fn found(words: &str, bytes: Range<usize>) -> Option<Self> {
        words.get(bytes.clone())?;
        let before = &words[..bytes.start];
        Some(Self::Match {
            bytes,
            stamp: crate::lookup::text_hash(words),
            line: before.bytes().filter(|&b| b == b'\n').count() + 1,
            column: before
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count()
                + 1,
        })
    }

    pub fn heading(&self) -> Option<&str> {
        match self {
            Self::Heading(words) => Some(words),
            _ => None,
        }
    }

    pub fn missing(&self) -> String {
        match self {
            Self::Heading(words) if words.starts_with('^') => {
                format!("This note has no block “{words}”.")
            }
            Self::Heading(words) | Self::Section { words, .. } => {
                format!("This note has no heading “{words}”.")
            }
            Self::Match { .. } | Self::Excerpt(..) => {
                "The passage changed. Search the note again.".into()
            }
        }
    }

    pub fn match_bytes(words: &str, bytes: Range<usize>, term: &str) -> Range<usize> {
        let map = crate::note_editor::projection::Projection::in_note(words, bytes.clone());
        let Some(hit) = crate::matching::first_found(map.text(), &[term.to_lowercase()]) else {
            return bytes;
        };
        bytes.start + map.source(hit.start, false)..bytes.start + map.source(hit.end, true)
    }

    pub fn range(&self, snapshot: &Snapshot) -> Option<Range<usize>> {
        match self {
            Self::Match { bytes, stamp, .. } => {
                (crate::lookup::text_hash(&snapshot.words) == *stamp).then(|| bytes.clone())
            }
            Self::Excerpt(line, term) => {
                let bytes = line.range(&snapshot.words)?;
                let Some(term) = term else {
                    return Some(bytes);
                };
                Some(Self::match_bytes(&snapshot.words, bytes, term))
            }
            Self::Section { index, words } => snapshot
                .headings()
                .as_slice()
                .get(*index)
                .filter(|heading| &heading.words == words)
                .map(|heading| heading.text.clone()),
            Self::Heading(words) => {
                let headings = snapshot.headings();
                let key = LinkHeading::of_link(words);
                if let LinkHeading::Block(id) = &key {
                    return headings.blocks(0..snapshot.words.len()).find_map(|block| {
                        let Kind::Words(line) = block.kind else {
                            return None;
                        };
                        let start = block_id_start(line)?;
                        (line[start + 1..].trim() == id)
                            .then_some(block.lines.start..block.lines.start + start)
                    });
                }
                headings
                    .iter()
                    .find(|heading| LinkHeading::heading(&heading.words) == key)
                    .map(|heading| heading.text.clone())
            }
        }
    }
}

#[derive(Default)]
pub struct Visits<V = u64, K = uuid::Uuid> {
    next: u64,
    last: std::collections::HashMap<(Option<uuid::Uuid>, K), V>,
}

impl<V: Clone + Default + PartialEq, K: Eq + std::hash::Hash> Visits<V, K> {
    pub fn resume(&self, campaign: Option<uuid::Uuid>, note: K) -> V {
        self.last
            .get(&(campaign, note))
            .cloned()
            .unwrap_or_default()
    }

    pub fn jump(
        &mut self,
        campaign: Option<uuid::Uuid>,
        note: K,
        visit: impl FnOnce(u64) -> V,
    ) -> V {
        self.next += 1;
        let visit = visit(self.next);
        self.restore(campaign, note, visit.clone());
        visit
    }

    pub fn restore(&mut self, campaign: Option<uuid::Uuid>, note: K, visit: V) {
        if visit == V::default() {
            self.last.remove(&(campaign, note));
        } else {
            self.last.insert((campaign, note), visit);
        }
    }
}
