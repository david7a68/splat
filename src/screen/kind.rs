//! What a tab shows, with its settings.
use super::{Pin, Span};
use crate::trackers::ActionRef;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    Kind(String),
    Words(String),
}

impl Title {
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

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Party,
    Encounters,
    Run,
    QuickActions(Vec<ActionRef>),
    Due,
    Rolls,
    CurrentScene,
    Section(Section),
    Lookup,
    Entry(Pin),
    /// A tab that this Splat cannot show keeps all its fields.
    Unknown {
        raw: Map<String, Value>,
        why: Why,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Newer,
    SecondLookup,
    Unreadable(String),
}

impl Why {
    pub fn words(&self) -> String {
        match self {
            Self::Newer => "This tile needs a newer Splat.".to_owned(),
            Self::SecondLookup => "This grid has another Lookup tile. A grid shows one.".to_owned(),
            Self::Unreadable(why) => {
                format!("Splat cannot read this tile in DM screen.json: {why}")
            }
        }
    }
}

pub const QUICK_MOST: usize = 9;
pub const QUICK_FULL: &str = "A tile holds nine quick actions.";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, from = "Option<String>")]
pub enum Target {
    #[default]
    ThisSession,
    Note(String),
}

impl From<Option<String>> for Target {
    fn from(path: Option<String>) -> Self {
        path.map_or(Self::ThisSession, Self::Note)
    }
}

impl Target {
    fn is_session(&self) -> bool {
        *self == Self::ThisSession
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    #[serde(rename = "note", default, skip_serializing_if = "Target::is_session")]
    pub target: Target,
    pub heading: String,
}

impl Section {
    /// The log of the session in play.
    pub fn log() -> Self {
        Self {
            target: Target::ThisSession,
            heading: crate::sessions::WHAT_HAPPENED.to_owned(),
        }
    }

    /// Both show one heading of one note.
    pub fn same(&self, other: &Self) -> bool {
        use crate::sessions::HeadingKey;
        self.target == other.target
            && HeadingKey::of(&self.heading) == HeadingKey::of(&other.heading)
    }

    fn summary(&self) -> String {
        let note = match &self.target {
            Target::ThisSession => "This session".into(),
            Target::Note(path) => {
                let stem = std::path::Path::new(path).file_stem();
                stem.unwrap_or_default().to_string_lossy()
            }
        };
        format!("{note} · {}", self.heading.trim())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub title: &'static str,
    pub about: &'static str,
    pub least: Span,
    pub default: Span,
}

const fn spec(
    title: &'static str,
    about: &'static str,
    least: (u16, u32),
    default: (u16, u32),
) -> Spec {
    let (least, default) = (span(least), span(default));
    Spec {
        title,
        about,
        least,
        default,
    }
}

const fn span((cols, rows): (u16, u32)) -> Span {
    Span { cols, rows }
}

const ENTRY_ABOUT: &str = "An entry you pin, to read in the tile.";
pub const ENTRY: Spec = spec("Entry", ENTRY_ABOUT, (3, 2), (4, 6));
pub const ENTRY_LEAST: Span = ENTRY.least;

const PLAIN: [(&str, Kind); 7] = [
    ("party", Kind::Party),
    ("encounters", Kind::Encounters),
    ("run", Kind::Run),
    ("due", Kind::Due),
    ("rolls", Kind::Rolls),
    ("current-scene", Kind::CurrentScene),
    ("lookup", Kind::Lookup),
];

impl Kind {
    /// The log of the session in play, by the heading that its editor finds.
    pub fn is_log(&self) -> bool {
        matches!(self, Self::Section(section) if section.same(&Section::log()))
    }

    pub fn spec(&self) -> Spec {
        match self {
            Self::Party => {
                let about = "Each player\u{2019}s HP, AC and passives.";
                spec("Party", about, (2, 2), (4, 3))
            }
            Self::Encounters => {
                let about = "The plan\u{2019}s fights and groups still to come.";
                spec("Fights and groups", about, (3, 2), (4, 4))
            }
            Self::Run => {
                let about = "The open fight: its round, whose turn, and each side.";
                spec("Fight", about, (2, 1), (3, 2))
            }
            Self::QuickActions(_) => {
                let about = "Tracker actions you choose, as buttons.";
                spec("Quick actions", about, (2, 1), (3, 2))
            }
            Self::Due => spec("Due", "Tracker notices that are due now.", (3, 2), (3, 3)),
            Self::Rolls => spec(
                "Rolls",
                "Recent dice rolls from D&D Beyond.",
                (3, 2),
                (4, 4),
            ),
            Self::CurrentScene => {
                let about = "The section you choose in the play bar.";
                spec("Current section", about, (3, 2), (4, 5))
            }
            Self::Section(_) => {
                let about = "The words under one heading of a note.";
                spec("Section", about, (3, 2), (4, 5))
            }
            Self::Entry(_) => ENTRY,
            // The second Lookup shows as soon as the first goes.
            Self::Lookup
            | Self::Unknown {
                why: Why::SecondLookup,
                ..
            } => {
                let about = "Search notes and entries in the grid.";
                spec("Lookup", about, (4, 6), (4, 8))
            }
            Self::Unknown { .. } => spec("Tile", "A tile this Splat cannot show.", (1, 1), (1, 1)),
        }
    }

    pub fn title(&self) -> Title {
        let title = match self {
            Self::Section(section) if !section.heading.trim().is_empty() => {
                return Title::Words(section.heading.trim().to_owned());
            }
            Self::Entry(pin) => return Title::Words(pin.name.clone()),
            Self::Unknown { raw, .. } => {
                let word = raw.get("kind").and_then(Value::as_str).unwrap_or_default();
                crate::design::reader::human_label(word)
            }
            _ => String::new(),
        };
        Title::Kind(if title.trim().is_empty() {
            self.spec().title.to_owned()
        } else {
            title
        })
    }

    pub fn summary(&self) -> Option<String> {
        Some(match self {
            Self::QuickActions(actions) => match actions.len().min(QUICK_MOST) {
                0 => "None chosen".to_owned(),
                1 => "1 action chosen".to_owned(),
                n => format!("{n} actions chosen"),
            },
            Self::Section(section) => section.summary(),
            Self::Unknown { why, .. } => match why {
                Why::Newer => "Needs a newer Splat",
                Why::SecondLookup => "This grid has another Lookup tile",
                Why::Unreadable(_) => "Its settings cannot be read",
            }
            .to_owned(),
            _ => return None,
        })
    }

    pub(super) fn read(
        mut tab: Map<String, Value>,
        has_lookup: &mut bool,
    ) -> (Self, Map<String, Value>) {
        match Self::decode(&tab, has_lookup) {
            Ok(kind) => {
                for name in kind.fields().keys() {
                    tab.remove(name);
                }
                if matches!(kind, Self::Section(_)) {
                    tab.remove("note");
                }
                (kind, tab)
            }
            Err(why) => (Self::Unknown { raw: tab, why }, Map::new()),
        }
    }

    fn decode(tab: &Map<String, Value>, has_lookup: &mut bool) -> Result<Self, Why> {
        let unreadable =
            |error: serde_json::Error| Why::Unreadable(super::file::sentence(&error.to_string()));
        let word = tab.get("kind").and_then(Value::as_str).unwrap_or_default();
        Ok(match word {
            "lookup" if *has_lookup => return Err(Why::SecondLookup),
            "quick-actions" => {
                let actions = tab.get("actions").map(Vec::deserialize).transpose();
                Self::QuickActions(actions.map_err(unreadable)?.unwrap_or_default())
            }
            "entry" => {
                let missing = || Why::Unreadable("The pin field is missing.".to_owned());
                let pin = tab.get("pin").ok_or_else(missing)?;
                Self::Entry(Pin::deserialize(pin).map_err(unreadable)?)
            }
            "section" => Self::Section(Section::deserialize(tab).map_err(unreadable)?),
            _ => {
                let plain = PLAIN.into_iter().find(|(name, _)| *name == word);
                let (_, kind) = plain.ok_or(Why::Newer)?;
                *has_lookup |= kind == Self::Lookup;
                kind
            }
        })
    }

    pub(super) fn fields(&self) -> Map<String, Value> {
        let (word, settings) = match self {
            Self::QuickActions(actions) => {
                ("quick-actions", serde_json::json!({ "actions": actions }))
            }
            Self::Section(section) => (
                "section",
                serde_json::to_value(section).expect("plain data"),
            ),
            Self::Entry(pin) => ("entry", serde_json::json!({ "pin": pin })),
            Self::Unknown { raw, .. } => return raw.clone(),
            _ => {
                let plain = PLAIN.iter().find(|(_, kind)| kind == self);
                (plain.expect("every other kind").0, Value::Null)
            }
        };
        let mut fields = Map::from_iter([("kind".to_owned(), Value::from(word))]);
        if let Value::Object(settings) = settings {
            fields.extend(settings);
        }
        fields
    }
}
