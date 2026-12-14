//! What a tile shows: its kind, with that kind's settings. A new kind is one variant of
//! [`Kind`], its row in [`Kind::spec`] and its word in the file ([`Kind::read`]), and one module
//! for its view (`gui::pages::screen::tiles`). Until a kind is built, a tile of it is
//! [`Kind::Unknown`]: its JSON is kept as it was, and it shows `This tile needs a newer Splat.`
use super::{Pin, Span};

/// A tile's title, by whose words it is: the tile draws a kind's name in the title's capitals
/// and the DM's words as they wrote them (`NPCs`, never `NPCS`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    /// The kind's own name (`Party`), or a newer kind's word in the file.
    Kind(String),
    /// The DM's words: a section tile's heading.
    Words(String),
}

impl Title {
    /// Its words, as written.
    pub fn words(&self) -> &str {
        match self {
            Self::Kind(words) | Self::Words(words) => words,
        }
    }
}

impl std::fmt::Display for Title {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.words())
    }
}
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A kind of tile.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The party, one item for each player.
    Party,
    /// The fights and groups of the plan that are still to come.
    Encounters,
    /// The open fight: its round, whose turn it is and its sides.
    Run,
    /// The quick actions chosen in its settings, as buttons.
    QuickActions(QuickActions),
    /// The Due list of the trackers.
    Due,
    /// Recent rolls received from the campaign's D&D Beyond stream.
    Rolls,
    /// The live section selected in the play bar, read from the session draft.
    CurrentScene,
    /// The words under one heading of a note (`Section`).
    Section(Section),
    /// The window's one Lookup, drawn in the grid in place of the side panel. A grid holds at
    /// most one ([`super::Grid::apply`]).
    Lookup,
    /// A pinned entry in one tab.
    Entry(Pin),
    /// A kind this Splat does not know or has not built yet.
    Unknown(Unknown),
}

/// A tile this Splat cannot show: the whole tile as the file holds it, every field with its
/// value, and why it cannot show it. Only a repair of its id or its place, or a move, may change
/// it (`file::write`).
#[derive(Clone, Debug, PartialEq)]
pub struct Unknown {
    raw: Map<String, Value>,
    why: CannotShow,
}

/// Why a tile cannot show, which its place says.
#[derive(Clone, Debug, PartialEq)]
pub enum CannotShow {
    /// A kind this Splat does not know or has not built yet.
    Newer,
    /// A second Lookup tile on one grid: a grid shows one.
    SecondLookup,
    /// Its settings cannot be read: the reader's words.
    Unreadable(String),
}

impl Unknown {
    /// What its place says.
    pub fn words(&self) -> String {
        match &self.why {
            CannotShow::Newer => "This tile needs a newer Splat.".to_owned(),
            CannotShow::SecondLookup => {
                "This grid has another Lookup tile. A grid shows one.".to_owned()
            }
            CannotShow::Unreadable(reason) => {
                format!("Splat cannot read this tile in DM screen.json: {reason}")
            }
        }
    }

    /// Why it cannot show.
    pub fn why(&self) -> &CannotShow {
        &self.why
    }

    /// Its `kind`, as the file names it.
    pub fn word(&self) -> Option<&str> {
        self.raw.get("kind").and_then(Value::as_str)
    }

    /// The whole tile as the file holds it.
    #[cfg(test)]
    pub fn raw(&self) -> &Map<String, Value> {
        &self.raw
    }
}

/// The most actions a quick-action tile holds: one for each digit key 1 to 9.
pub const QUICK_MOST: usize = 9;

/// Why a tile takes no tenth action (`Nine::push`).
pub const QUICK_FULL: &str = "A tile holds nine quick actions.";

/// At most [`QUICK_MOST`] actions, in order: the actions a quick-action tile holds. Only
/// [`QuickActions::from_list`] (the first nine of a file's list) and [`Nine::push`] (which
/// refuses a tenth) fill one, so a tile never builds more than nine buttons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nine(Vec<crate::trackers::ActionRef>);

/// A tenth action, which a tile does not take ([`QUICK_FULL`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

impl Nine {
    /// `action` last, while there is room for it.
    pub fn push(&mut self, action: crate::trackers::ActionRef) -> Result<(), Full> {
        if self.is_full() {
            return Err(Full);
        }
        self.0.push(action);
        Ok(())
    }

    /// Take `action` out; whether it was there.
    pub fn remove(&mut self, action: &crate::trackers::ActionRef) -> bool {
        let before = self.0.len();
        self.0.retain(|held| held != action);
        self.0.len() != before
    }

    /// Move a chosen action by one key. A late press uses the reference, not
    /// the old place. Entries beyond the ninth are outside this list.
    pub fn move_action(&mut self, action: &crate::trackers::ActionRef, earlier: bool) {
        let Some(at) = self.0.iter().position(|held| held == action) else {
            return;
        };
        let next = if earlier {
            at.saturating_sub(1)
        } else {
            at + 1
        };
        if next < self.0.len() {
            self.0.swap(at, next);
        }
    }

    pub fn is_full(&self) -> bool {
        self.0.len() >= QUICK_MOST
    }

    pub fn as_slice(&self) -> &[crate::trackers::ActionRef] {
        &self.0
    }
}

/// A quick-action tile's settings: the quick actions chosen, in the order the DM ticked them,
/// each by its reference (`trackers::ActionRef`). The file keeps a reference whose action is no
/// longer in play; the tile shows it as missing. The tile holds the first nine the file names
/// ([`Nine`]); Splat keeps the entries past them as the file has them (`beyond`), shows how many
/// there are, and writes them back after the nine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickActions {
    held: Nine,
    beyond: Vec<crate::trackers::ActionRef>,
}

impl QuickActions {
    /// The settings of a file's list, in its order: its first nine held, the rest kept.
    pub fn from_list(mut list: Vec<crate::trackers::ActionRef>) -> Self {
        let beyond = list.split_off(list.len().min(QUICK_MOST));
        Self {
            held: Nine(list),
            beyond,
        }
    }

    /// The settings a form made: the nine it holds, then the file's entries past them that it
    /// kept, less those the nine now hold (an entry the DM ticked into the nine moves there).
    pub fn new(held: Nine, mut beyond: Vec<crate::trackers::ActionRef>) -> Self {
        beyond.retain(|kept| !held.0.contains(kept));
        Self { held, beyond }
    }

    /// The actions the tile holds: at most nine.
    pub fn held(&self) -> &Nine {
        &self.held
    }

    /// The file's entries past the ninth, as it has them.
    pub fn beyond(&self) -> &[crate::trackers::ActionRef] {
        &self.beyond
    }

    /// No action chosen (the file names none).
    pub fn is_empty(&self) -> bool {
        self.held.0.is_empty() && self.beyond.is_empty()
    }

    /// The whole list as the file keeps it: the nine, then the rest.
    fn list(&self) -> Vec<&crate::trackers::ActionRef> {
        self.held.0.iter().chain(&self.beyond).collect()
    }

    /// What the chosen action `reference` names among all the trackers' quick actions
    /// (`Trackers::quick_actions`, before any view leaves one out): those whose reference is
    /// its own, by tracker, line, label and what it does. Two equal actions are `Many`, and the
    /// tile presses neither: it never guesses, and never takes an action by its place.
    pub fn resolve<'a>(
        reference: &crate::trackers::ActionRef,
        actions: &'a [crate::trackers::view::QuickAction],
    ) -> super::resolved::Resolved<&'a crate::trackers::view::QuickAction> {
        super::resolved::Resolved::from_matches(
            actions
                .iter()
                .filter(|action| action.reference == *reference),
        )
    }
}

/// The note a section tile reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The note of the session being played: the tile follows to the next session.
    ThisSession,
    /// One note of the campaign, by its path from the campaign's root.
    Note(String),
}

/// A section tile's settings: the note and the heading whose words it shows. In the file, a
/// tile's `heading` and, for a note of the campaign, its `note` (a path from the campaign's
/// root); with no `note`, the tile is on this session's note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SectionFields", into = "SectionFields")]
pub struct Section {
    pub target: Target,
    /// The heading's words, found without regard to case (`sessions::section`).
    pub heading: String,
}

/// A section tile's settings as the file holds them.
#[derive(Serialize, Deserialize)]
struct SectionFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    heading: String,
}

impl SectionFields {
    /// Its fields' names in the file: the tile keeps the others (`Tile::extra`).
    const NAMES: &[&str] = &["note", "heading"];
}

impl From<SectionFields> for Section {
    fn from(fields: SectionFields) -> Self {
        Self {
            target: fields.note.map_or(Target::ThisSession, Target::Note),
            heading: fields.heading,
        }
    }
}

impl From<Section> for SectionFields {
    fn from(section: Section) -> Self {
        Self {
            note: match section.target {
                Target::ThisSession => None,
                Target::Note(path) => Some(path),
            },
            heading: section.heading,
        }
    }
}

impl Section {
    /// A tile on this session's heading `heading`.
    pub fn this_session(heading: impl Into<String>) -> Self {
        Self {
            target: Target::ThisSession,
            heading: heading.into(),
        }
    }

    /// The settings in the Arrange title hint:
    /// `This session · NPCs`, or `Gate Mechanics · Forced trips`: the note, then the heading.
    pub fn summary(&self) -> String {
        let heading = self.heading.trim();
        match &self.target {
            Target::ThisSession => format!("This session · {heading}"),
            Target::Note(path) => {
                let note = std::path::Path::new(path)
                    .file_stem()
                    .map_or_else(|| path.clone(), |stem| stem.to_string_lossy().into_owned());
                format!("{note} · {heading}")
            }
        }
    }

    /// Its fields in the file, beside its `kind` (the write keeps them).
    pub fn fields(&self) -> Map<String, Value> {
        let mut fields = Map::new();
        fields.insert("kind".to_owned(), Value::from("section"));
        if let Ok(Value::Object(settings)) = serde_json::to_value(self) {
            fields.extend(settings);
        }
        fields
    }
}

/// A kind's title, what it shows (one line, under its title in the `Add tile` and `Add tab`
/// menus), least span (below which a resize stops) and default span (for a new tile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub title: &'static str,
    pub about: &'static str,
    pub least: Span,
    pub default: Span,
}

/// A quick-action tile's `kind` in the file.
const QUICK_ACTIONS: &str = "quick-actions";
const CURRENT_SCENE: &str = "current-scene";

pub const ENTRY_LEAST: Span = span(3, 2);

/// An entry tab's spec, which the `Add tab` menu offers before an entry is chosen.
pub const ENTRY: Spec = Spec {
    title: "Entry",
    about: "An entry you pin, to read in the tile.",
    least: ENTRY_LEAST,
    default: span(4, 6),
};

const fn span(cols: u16, rows: u32) -> Span {
    Span { cols, rows }
}

impl Kind {
    /// Its title, least span and default span (`docs/design-system.md`, The tile).
    pub fn spec(&self) -> Spec {
        match self {
            Self::Party => Spec {
                title: "Party",
                about: "Each player\u{2019}s HP, AC and passives.",
                least: span(2, 2),
                default: span(4, 3),
            },
            Self::Encounters => Spec {
                title: "Fights and groups",
                about: "The plan\u{2019}s fights and groups still to come.",
                least: span(3, 2),
                default: span(4, 4),
            },
            Self::Run => Spec {
                title: "Fight",
                about: "The open fight: its round, whose turn, and each side.",
                least: span(2, 1),
                default: span(3, 2),
            },
            Self::QuickActions(_) => Spec {
                title: "Quick actions",
                about: "Tracker actions you choose, as buttons.",
                least: span(2, 1),
                default: span(3, 2),
            },
            Self::Due => Spec {
                title: "Due",
                about: "Tracker notices that are due now.",
                // Three columns: at the least width a notice's words keep room for three words
                // on their first line beside `Done`.
                least: span(3, 2),
                default: span(3, 3),
            },
            Self::Rolls => Spec {
                title: "Rolls",
                about: "Recent dice rolls from D&D Beyond.",
                least: span(3, 2),
                default: span(4, 4),
            },
            Self::CurrentScene => Spec {
                title: "Current section",
                about: "The section you choose in the play bar.",
                least: span(3, 2),
                default: span(4, 5),
            },
            Self::Section(_) => Spec {
                title: "Section",
                about: "The words under one heading of a note.",
                least: span(3, 2),
                default: span(4, 5),
            },
            Self::Entry(_) => ENTRY,
            Self::Lookup => Spec {
                title: "Lookup",
                about: "Search notes and entries in the grid.",
                least: span(4, 6),
                default: span(4, 8),
            },
            // It may have any place: it shows one line.
            Self::Unknown(_) => Spec {
                title: "Tile",
                about: "A tile this Splat cannot show.",
                least: span(1, 1),
                default: span(1, 1),
            },
        }
    }

    /// The tile's title: the DM's words for a section tile (its heading), else the kind's name
    /// (for a kind this Splat does not know, its word in the file with a capital: `Entries`).
    pub fn title(&self) -> Title {
        match self {
            Self::Section(section) if !section.heading.trim().is_empty() => {
                Title::Words(section.heading.trim().to_owned())
            }
            Self::Entry(pin) => Title::Words(pin.name.clone()),
            Self::Unknown(unknown) => Title::Kind(
                unknown
                    .word()
                    .map(crate::design::reader::human_label)
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or_else(|| self.spec().title.to_owned()),
            ),
            Self::Section(_)
            | Self::Party
            | Self::Encounters
            | Self::Run
            | Self::QuickActions(_)
            | Self::Due
            | Self::Rolls
            | Self::CurrentScene
            | Self::Lookup => Title::Kind(self.spec().title.to_owned()),
        }
    }

    /// The Arrange title hint when the settings say more than the title alone.
    pub fn summary(&self) -> Option<String> {
        match self {
            Self::Party
            | Self::Encounters
            | Self::Run
            | Self::Due
            | Self::Rolls
            | Self::CurrentScene
            | Self::Lookup => None,
            Self::QuickActions(quick) => Some(match quick.held().as_slice().len() {
                0 => "None chosen".to_owned(),
                1 => "1 action chosen".to_owned(),
                n => format!("{n} actions chosen"),
            }),
            Self::Section(section) => Some(section.summary()),
            Self::Entry(_) => None,
            Self::Unknown(unknown) => Some(
                match unknown.why() {
                    CannotShow::Newer => "Needs a newer Splat",
                    CannotShow::SecondLookup => "This grid has another Lookup tile",
                    CannotShow::Unreadable(_) => "Its settings cannot be read",
                }
                .to_owned(),
            ),
        }
    }

    /// The kind a tile names (`"kind": "party"`), from the whole tile as the file holds it,
    /// with the tile's fields that this Splat does not know (a newer Splat's), which the tile
    /// keeps (`Tile::extra`). A kind it does not know, or whose settings do not read, keeps the
    /// whole tile ([`Kind::Unknown`]). A kind with settings takes its own fields out of what it
    /// leaves.
    pub fn read(mut tile: Map<String, Value>) -> (Self, Map<String, Value>) {
        let known = match tile.get("kind").and_then(Value::as_str) {
            Some("party") => Self::Party,
            Some("encounters") => Self::Encounters,
            Some("run") => Self::Run,
            Some("due") => Self::Due,
            Some("rolls") => Self::Rolls,
            Some(CURRENT_SCENE) => Self::CurrentScene,
            // Settings that do not read keep the whole tile, and say why.
            Some(QUICK_ACTIONS) => match tile
                .get("actions")
                .map(|actions| serde_json::from_value(actions.clone()))
                .transpose()
            {
                Ok(actions) => {
                    Self::QuickActions(QuickActions::from_list(actions.unwrap_or_default()))
                }
                Err(reason) => {
                    let why = CannotShow::Unreadable(sentence(&reason.to_string()));
                    return (Self::kept(tile, why), Map::new());
                }
            },
            Some("lookup") => Self::Lookup,
            Some("entry") => match tile.get("pin").cloned().map(serde_json::from_value) {
                Some(Ok(pin)) => {
                    tile.remove("pin");
                    Self::Entry(pin)
                }
                Some(Err(reason)) => {
                    let why = CannotShow::Unreadable(sentence(&reason.to_string()));
                    return (Self::kept(tile, why), Map::new());
                }
                None => {
                    let why = CannotShow::Unreadable("The pin field is missing.".to_owned());
                    return (Self::kept(tile, why), Map::new());
                }
            },
            Some("section") => {
                match serde_json::from_value::<Section>(Value::Object(tile.clone())) {
                    Ok(section) => {
                        for field in SectionFields::NAMES {
                            tile.remove(*field);
                        }
                        Self::Section(section)
                    }
                    Err(reason) => {
                        let why = CannotShow::Unreadable(sentence(&reason.to_string()));
                        return (Self::kept(tile, why), Map::new());
                    }
                }
            }
            _ => {
                let why = if tile.contains_key("tabs") {
                    CannotShow::Unreadable("The tabs field must be a list.".to_owned())
                } else {
                    CannotShow::Newer
                };
                return (Self::kept(tile, why), Map::new());
            }
        };
        tile.remove("kind");
        // A kind's own settings leave what it keeps as unknown.
        if let Self::QuickActions(_) = known {
            tile.remove("actions");
        }
        (known, tile)
    }

    /// Its `kind` and that kind's settings, as the file holds them (a tile this Splat cannot
    /// show: the whole tile).
    pub fn fields(&self) -> Map<String, Value> {
        let word = |word: &str| Map::from_iter([("kind".to_owned(), Value::from(word))]);
        match self {
            Self::Party => word("party"),
            Self::Encounters => word("encounters"),
            Self::Run => word("run"),
            Self::Due => word("due"),
            Self::Rolls => word("rolls"),
            Self::CurrentScene => word(CURRENT_SCENE),
            Self::QuickActions(quick) => {
                let mut fields = word(QUICK_ACTIONS);
                fields.insert(
                    "actions".to_owned(),
                    serde_json::to_value(quick.list()).expect("references are plain data"),
                );
                fields
            }
            Self::Section(section) => section.fields(),
            Self::Lookup => word("lookup"),
            Self::Entry(pin) => {
                let mut fields = word("entry");
                fields.insert(
                    "pin".to_owned(),
                    serde_json::to_value(pin).expect("a pin is plain data"),
                );
                fields
            }
            Self::Unknown(unknown) => unknown.raw.clone(),
        }
    }

    /// A tile Splat cannot show (a kind it does not know, a second Lookup tile, settings that do
    /// not read): the whole tile kept, so a write keeps it as the file had it.
    pub(super) fn kept(raw: Map<String, Value>, why: CannotShow) -> Self {
        Self::Unknown(Unknown { raw, why })
    }

    /// Whether it is the Lookup tile, of which a grid holds at most one.
    pub fn is_lookup(&self) -> bool {
        matches!(self, Self::Lookup)
    }
}

/// A reader's words as a sentence: a capital and an end mark.
pub(super) fn sentence(words: &str) -> String {
    let mut letters = words.trim().chars();
    let mut sentence: String = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    if !sentence.ends_with(['.', '?', '!']) {
        sentence.push('.');
    }
    sentence
}
