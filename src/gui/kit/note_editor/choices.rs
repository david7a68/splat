//! The rows of the link picker: notes, headings and blocks of a note, note types, commands.
use super::commands::{Command, commands};
use super::link_source::{NoteKey, NoteLinks};
use crate::gui::kit::picker::{Detail, PickerRow, PickerSource};
use crate::gui::links::offers::BEST;
use crate::lookup::NoteFile;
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
    /// The file that the link stands in.
    pub from: Option<NoteFile>,
    pub mode: Mode,
    /// The headings and blocks of the note itself, for a link that starts with `#`.
    pub local: Option<Vec<String>>,
    /// The new note's name while its type is chosen, or the key of the typed command.
    pub subject: String,
    /// The notes of tonight: the rows while no words are typed.
    pub near: Vec<NoteKey>,
    /// The list has more matches than it shows.
    pub more: Cell<bool>,
}

/// The World types that a new name takes at once, next to a plain note.
pub(crate) const FIRST_KINDS: [&WorldDefinition; 2] =
    [&WorldDefinition::NPC, &WorldDefinition::LOCATION];

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LinkKey {
    ChooseType,
    /// A new note of this type with the typed name.
    Make(WorldType),
    Section(Option<NoteKey>, String),
    Type(WorldType),
    Note(NoteKey),
    Command(Command),
}

impl crate::gui::kit::Identity<LinkView> for LinkKey {}

#[derive(Default)]
pub(crate) struct Found {
    rows: Vec<(LinkKey, SharedString, Detail)>,
    second_part: Option<(usize, &'static str)>,
    creates: bool,
    ranked: bool,
    /// The row that Enter takes.
    enter: usize,
}

impl Found {
    fn of(rows: Vec<(LinkKey, SharedString, Detail)>) -> Self {
        Self {
            rows,
            ..Self::default()
        }
    }
}

pub(crate) struct Rows;

impl PickerSource<LinkView> for Rows {
    type Key = LinkKey;
    type Matches = Found;
    type Revision = (Mode, u64, usize, String);

    fn revision(&self, view: &LinkView) -> Self::Revision {
        let (links, near) = (view.links.revision(), view.near.len());
        (view.mode, links, near, view.subject.clone())
    }

    fn find(&self, view: &LinkView, words: &str) -> Found {
        view.more.set(false);
        let creates = |query: &str| {
            !query.is_empty() && !crate::lookup::filters::Query::parse(query).filtered()
        };
        match view.mode {
            Mode::Notes => sections(view, words).unwrap_or_else(|| {
                let query = view.links.link_text(words).name;
                notes(view, query, creates(query) && view.links.ready())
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
                Found::of(kinds.map(row).collect())
            }
            Mode::Create(_) => Found {
                creates: creates(words),
                ranked: true,
                ..Found::of(Vec::new())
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
                let block =
                    |command: &Command| matches!(command, Command::Format(_) | Command::Table(_));
                let last = found.iter().rposition(block);
                let second_part = last.map(|at| (at + 1, "New notes and images"));
                Found {
                    second_part,
                    ..Found::of(found.into_iter().map(row).collect())
                }
            }
        }
    }

    fn row_icon(&self, view: &LinkView, key: &LinkKey) -> Option<&'static str> {
        match key {
            LinkKey::Note(key) => view.links.icon(key),
            _ => None,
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

    fn alternate_detail(&self, view: &LinkView, way: usize, words: &str) -> Option<Detail> {
        let kind = FIRST_KINDS.get(way)?.kind();
        let name = view.links.link_text(words).name;
        let to = view.links.destination(name, &kind);
        Some(Detail::Words(to.unwrap_or_else(|why| why).into()))
    }

    fn ranked(&self, found: &Found) -> bool {
        found.ranked
    }

    fn preselect(&self, _: &LinkView, found: &Found, _: &str) -> Option<usize> {
        Some(found.enter)
    }

    fn suggests(&self, view: &LinkView) -> bool {
        matches!(view.mode, Mode::Notes | Mode::Types | Mode::Commands(_))
    }

    fn second_part(&self, found: &Found) -> Option<(usize, &'static str)> {
        found.second_part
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

fn notes(view: &LinkView, query: &str, creates: bool) -> Found {
    let offers = view.links.offers(&view.near, view.from.as_ref(), query);
    view.more.set(offers.more);
    let enter = offers.enter(creates);
    let rows = offers.rows.into_iter().map(|row| {
        let detail = row.detail.unwrap_or(Detail::Words("".into()));
        (LinkKey::Note(row.key), row.words, detail)
    });
    Found {
        rows: rows.collect(),
        second_part: offers.second_part,
        creates,
        ranked: true,
        enter,
    }
}

fn sections(view: &LinkView, words: &str) -> Option<Found> {
    let typed = view.links.link_text(words);
    let part = typed.heading?;
    let (file, anchors) = if typed.name.is_empty() {
        (None, view.local.clone()?)
    } else {
        let (key, found) = view.links.sections(typed.name, view.from.as_ref())?;
        (Some(key), found)
    };
    let mut seen = std::collections::HashMap::new();
    for anchor in &anchors {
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
    view.more.set(found.len() > BEST);
    found.truncate(BEST);
    let rows = found.into_iter().map(|(_, anchor, count)| {
        let detail = match &file {
            _ if count > 1 => Detail::Words("First match. Use a block ID for others.".into()),
            Some(NoteKey::File { path, .. }) => Detail::Path(path.clone()),
            _ => Detail::Words("This note".into()),
        };
        let key = LinkKey::Section(file.clone(), anchor.clone());
        (key, format!("#{anchor}").into(), detail)
    });
    Some(Found::of(rows.collect()))
}
