//! The rows of the link picker: notes, headings and blocks of a note, note types, commands.
use super::commands::{Command, commands};
use super::link_source::{BEST, NoteKey, NoteLinks};
use crate::gui::kit::picker::{Detail, PickerRow, PickerSource};
use crate::world::{BUILTINS, WorldDefinition, WorldType};
use gpui::SharedString;
use splat_content_ui::note_draft::headings::LinkHeading;
use std::cell::Cell;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Notes,
    Types,
    Create(&'static WorldDefinition),
    Commands(bool),
}

pub(crate) struct LinkView {
    pub links: NoteLinks,
    pub mode: Mode,
    /// The headings and blocks of the note itself, for a link that starts with `#`.
    pub local: Option<Vec<String>>,
    /// The new note's name while its type is chosen, or the key of the typed command.
    pub subject: String,
    /// How many notes the list shows, of how many found.
    pub found: Cell<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LinkKey {
    ChooseType,
    /// A heading or block, of another note or of this one.
    Section(Option<NoteKey>, String),
    Type(WorldType),
    Note(NoteKey),
    Command(Command),
}

#[derive(Default)]
pub(crate) struct Found {
    rows: Vec<(LinkKey, SharedString, Detail)>,
    creates: bool,
    ranked: bool,
    /// The row that Enter takes at once.
    first: Option<usize>,
    /// Only prose holds the words: create, unless the DM opened the list on chosen words.
    prose: bool,
}

pub(crate) struct Rows;

impl PickerSource<LinkView> for Rows {
    type Key = LinkKey;
    type Matches = Found;
    type Revision = (Mode, u64, String);

    fn revision(&self, view: &LinkView) -> Self::Revision {
        (view.mode, view.links.revision(), view.subject.clone())
    }

    fn find(&self, view: &LinkView, words: &str) -> Found {
        view.found.set((0, 0));
        let creates = |query: &str| {
            !query.is_empty() && !crate::lookup::filters::Query::parse(query).filtered()
        };
        match view.mode {
            Mode::Notes => sections(view, words).unwrap_or_else(|| {
                let query = view.links.link_text(words).name;
                Found {
                    creates: creates(query),
                    ..notes(view, query)
                }
            }),
            Mode::Types => {
                let choices = view.links.custom_types();
                let custom = choices.find(words, &[]);
                let custom = choices.rows(&custom, 0..custom.len());
                let builtin = BUILTINS.iter().filter(|kind| kind.key.contains(words));
                let kinds = builtin
                    .map(WorldDefinition::kind)
                    .chain(custom.into_iter().map(|row| row.key));
                let row = |kind: WorldType| {
                    let to = view.links.destination(&view.subject, &kind);
                    let label = crate::world::type_label(&kind).into();
                    let detail = Detail::Words(to.unwrap_or_else(|why| why).into());
                    (LinkKey::Type(kind), label, detail)
                };
                Found {
                    rows: kinds.map(row).collect(),
                    first: Some(0),
                    ..Found::default()
                }
            }
            Mode::Create(_) => Found {
                creates: creates(words),
                ranked: true,
                first: Some(0),
                ..Found::default()
            },
            Mode::Commands(block) => {
                let mut found = commands(words, block);
                found.retain(|command| !matches!(command, Command::Table(Err(_))));
                let alone = found.len() == 1;
                let row = |command: Command| {
                    let hint = command.hint(alone, &view.links, &view.subject);
                    let detail = Detail::Words(hint.into());
                    (LinkKey::Command(command), command.word().into(), detail)
                };
                Found {
                    rows: found.into_iter().map(row).collect(),
                    first: Some(0),
                    ..Found::default()
                }
            }
        }
    }

    fn count(&self, found: &Found) -> usize {
        found.rows.len()
    }

    fn allow_create(&self, _: &LinkView, found: &Found, _: &str) -> bool {
        found.creates
    }

    fn create_detail(&self, view: &LinkView, words: &str) -> Option<Detail> {
        let to = match view.mode {
            Mode::Notes => {
                let name = view.links.link_text(words).name;
                view.links.destination(name, &WorldType::NONE)
            }
            Mode::Create(definition) => view.links.destination(words, &definition.kind()),
            _ => return None,
        };
        Some(Detail::Words(to.unwrap_or_else(|why| why).into()))
    }

    fn ranked(&self, found: &Found) -> bool {
        found.ranked
    }

    fn preselect(&self, _: &LinkView, found: &Found, _: &str, opened: bool) -> Option<usize> {
        if found.prose {
            return (!opened).then_some(found.rows.len());
        }
        found.first
    }

    fn rows(&self, _: &LinkView, found: &Found, range: Range<usize>) -> Vec<PickerRow<LinkKey>> {
        let rows = found.rows.iter().skip(range.start).take(range.len());
        rows.map(|(key, words, detail)| PickerRow {
            key: key.clone(),
            words: words.clone(),
            detail: Some(detail.clone()),
        })
        .collect()
    }

    fn position(&self, _: &LinkView, found: &Found, key: &LinkKey) -> Option<usize> {
        found.rows.iter().position(|row| row.0 == *key)
    }
}

fn notes(view: &LinkView, query: &str) -> Found {
    let links = &view.links;
    let rank = |at: usize| links.completion_rank(at, query);
    let (mut hits, total) = if query.is_empty() {
        (Vec::new(), 0)
    } else {
        links.find(query, BEST)
    };
    hits.sort_by_cached_key(|&at| rank(at).unwrap_or((u8::MAX, false)));
    view.found.set((hits.len(), total));
    let best = hits.first().and_then(|&at| rank(at));
    let tie = best.is_some() && hits.get(1).is_some_and(|&at| rank(at) == best);
    let rows = hits.iter().filter_map(|&at| {
        let row = links.row(at)?;
        let mut words = row.words;
        if let Some(alias) = links.matched_alias(at, query) {
            words = format!("{words} · {alias}").into();
        }
        if tie
            && rank(at) == best
            && let Some(kind) = links.note_type(at)
        {
            words = format!("{words} · {kind}").into();
        }
        let detail = row.detail.unwrap_or(Detail::Words("".into()));
        Some((LinkKey::Note(row.key), words, detail))
    });
    Found {
        rows: rows.collect(),
        ranked: true,
        first: (!tie).then_some(0),
        prose: best.is_none() && !hits.is_empty(),
        ..Found::default()
    }
}

/// The headings and blocks for the words after `#`.
fn sections(view: &LinkView, words: &str) -> Option<Found> {
    let typed = view.links.link_text(words);
    let part = typed.heading?;
    let other;
    let (file, anchors) = if typed.name.is_empty() {
        (None, view.local.as_ref()?)
    } else {
        let (key, found) = view.links.sections(typed.name)?;
        other = found;
        (Some(key), &other)
    };
    let mut seen = std::collections::HashMap::new();
    for anchor in anchors {
        *seen.entry(LinkHeading::of_link(anchor)).or_insert(0) += 1;
    }
    let mut found: Vec<_> = anchors
        .iter()
        .filter_map(|anchor| {
            let count = seen.remove(&LinkHeading::of_link(anchor))?;
            let lower = anchor.to_lowercase();
            let rank = (lower != part, !lower.starts_with(part));
            lower.contains(part).then_some((rank, anchor, count))
        })
        .collect();
    found.sort_by_key(|(rank, ..)| *rank);
    let total = found.len();
    found.truncate(BEST);
    view.found.set((found.len(), total));
    let rows = found.into_iter().map(|(_, anchor, count)| {
        let detail = match &file {
            _ if count > 1 => Detail::Words("First match. Use a block ID for others.".into()),
            Some(NoteKey::File { path, .. }) => Detail::Path(path.clone()),
            _ => Detail::Words("This note".into()),
        };
        let key = LinkKey::Section(file.clone(), anchor.clone());
        (key, format!("#{anchor}").into(), detail)
    });
    Some(Found {
        rows: rows.collect(),
        first: Some(0),
        ..Found::default()
    })
}
