//! Typed World properties: how each value reads, its links and the note that a new link makes.
use super::{Entry, Item, Value, WorldDefinition, WorldType, stories, world_field, world_type};
use splat::content::{
    links::{Inside, LinkText},
    uses::link_spans,
};

pub const VISIBILITY: &[&str] = &["DM only", "Known to party", "Partially revealed"];

macro_rules! text_fields {
    ($($id:ident: $key:literal, $name:literal, $hint:expr;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        pub enum InlineField { $($id,)+ }

        impl InlineField {
            pub(super) const ALL: &'static [Self] = &[$(Self::$id,)+];

            pub fn of_key(key: &str) -> Option<Self> {
                match key {
                    $($key => Some(Self::$id),)+
                    _ => None,
                }
            }

            pub fn key(self) -> &'static str {
                match self { $(Self::$id => $key,)+ }
            }

            pub(crate) fn name(self) -> &'static str {
                match self { $(Self::$id => $name,)+ }
            }

            pub fn hint(self) -> &'static str {
                match self { $(Self::$id => $hint,)+ }
            }

            pub fn input_id(self) -> &'static str {
                match self { $(Self::$id => concat!("world-", $key),)+ }
            }
        }
    };
}

text_fields! {
    When: "when", "When", "E.g. 120 years ago";
    Until: "until", "Until", "E.g. 90 years ago";
    Occupation: "occupation", "Occupation", "E.g. ferryman";
    Species: "species", "Species", "E.g. human";
    Pronouns: "pronouns", "Pronouns", "E.g. they/them";
    Disposition: "disposition", "Disposition toward party", "E.g. friendly";
    Role: "role", "Role in organization", "E.g. guild treasurer";
    Category: "category", "Category", "E.g. guild, town or festival";
    Population: "population", "Population", "E.g. about 500";
    Government: "government", "Government", "E.g. town council";
    Environment: "environment", "Environment", "E.g. coastal forest";
    Outcome: "outcome", "Outcome", "What changed?";
    Priority: "priority", "Priority", "E.g. urgent";
    Reward: "reward", "Reward", "E.g. 100 gp";
    Tags: "tags", "Tags", "E.g. harbor; guild";
    Aliases: "aliases", "Aliases", "E.g. The Fox; Red";
    Image: "image", "Image", "E.g. Art/Harbor.png";
    Visibility: "visibility", "Visibility", "DM only, Known to party or Partially revealed";
    Relationships: "relationships", "Relationships", "Mentor of [[Mara]]; Owes [[Rook]]";
    Status: "status", "Status", "E.g. alive";
}

impl InlineField {
    /// Whether half of a value may be saved while the DM still writes it.
    pub(super) fn autosaves(self) -> bool {
        !matches!(self, Self::Visibility | Self::Relationships)
    }

    /// The usual words of the value, for a menu. Only Visibility has no others.
    pub fn choices(self, entry: &Entry) -> &'static [&'static str] {
        match self {
            Self::Status => (world_type(entry).definition()).map_or(&[], |kind| kind.statuses),
            Self::Visibility => VISIBILITY,
            Self::Priority => &["urgent", "normal", "low"],
            _ => &[],
        }
    }

    /// Whether the note has this word from the menu now.
    pub fn says(self, entry: &Entry, word: &str) -> bool {
        self.read(entry).trim().eq_ignore_ascii_case(word)
    }

    pub fn label(self, item: &Item) -> &'static str {
        match self {
            Self::Status if !stories::is_story(item) => self.name(),
            _ => splat::content::formats::own_label(self.key(), world_type(&item.entry).as_str())
                .unwrap_or(self.name()),
        }
    }

    pub fn read(self, entry: &Entry) -> String {
        self.words(world_field(entry, self.key()))
    }

    fn is_list(self) -> bool {
        matches!(self, Self::Tags | Self::Aliases | Self::Relationships)
    }

    pub(super) fn words(self, value: Option<&Value>) -> String {
        let Some(value) = value else {
            return String::new();
        };
        if self.is_list() {
            return splat::content::formats::one_or_many(value)
                .into_iter()
                .map(escape_item)
                .collect::<Vec<_>>()
                .join("; ");
        }
        value.as_str().unwrap_or_default().to_owned()
    }

    /// A list is filtered by its last item, including an empty one after a separator.
    pub fn suggestion_filter(self, words: &str) -> String {
        if !self.is_list() {
            return words.trim().to_owned();
        }
        let last = split_list(words).0.pop().unwrap_or_default();
        if self == Self::Relationships && last.contains("[[") {
            return String::new();
        }
        last
    }

    /// Complete the typed item or append a new one to an unchanged list.
    pub fn with_suggestion(self, words: &str, filter: &str, value: String) -> String {
        if !self.is_list() {
            return value;
        }
        let (mut items, start) = split_list(words);
        if !filter.is_empty() {
            items.pop();
        }
        if self != Self::Relationships && items.contains(&value) {
            return match filter.is_empty() {
                true => words.to_owned(),
                false => words[..start.saturating_sub(1)].to_owned(),
            };
        }
        let value = escape_item(&value);
        if !filter.is_empty() || words[start..].trim().is_empty() {
            let prefix = &words[..words.len() - words[start..].trim_start().len()];
            return format!("{prefix}{value}");
        }
        // A final backslash must not turn the new separator into a literal semicolon.
        let space = if words.ends_with('\\') { " " } else { "" };
        format!("{words}{space}; {value}")
    }

    pub fn value(self, words: &str) -> Result<Value, String> {
        let words = words.trim();
        if self.is_list() {
            let items = list_items(words);
            if self == Self::Relationships
                && items.iter().any(|item| named_relationship(item).is_none())
            {
                return Err("Give each relationship a name and a link, such as Mentor of [[Mara]]. Separate relationships with a semicolon.".into());
            }
            return Ok(Value::Sequence(
                items.into_iter().map(Value::from).collect(),
            ));
        }
        if self != Self::Status && words.is_empty() {
            return Ok(Value::Null);
        }
        if self == Self::Visibility {
            return VISIBILITY
                .iter()
                .find(|v| v.eq_ignore_ascii_case(words))
                .map(|v| Value::from(*v))
                .ok_or_else(|| "Choose DM only, Known to party or Partially revealed.".into());
        }
        Ok(words.into())
    }
}

pub(super) fn escape_item(words: &str) -> String {
    words.replace('\\', "\\\\").replace(';', "\\;")
}

pub fn add_relationship(words: &str, link: &str) -> Option<String> {
    let words = words.trim_end();
    let completed = format!("{words} {}; ", escape_item(link));
    named_relationship(list_items(&completed).last()?)?;
    Some(completed)
}

pub(super) fn list_items(words: &str) -> Vec<String> {
    let (mut items, _) = split_list(words);
    items.retain(|word| !word.is_empty());
    items
}

/// Decoded items and the start of the final item in the original spelling.
fn split_list(words: &str) -> (Vec<String>, usize) {
    let mut items = Vec::new();
    let mut start = 0;
    let mut current = String::new();
    let mut chars = words.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        match ch {
            ';' => {
                start = at + 1;
                items.push(current.trim().to_owned());
                current.clear();
            }
            '\\' => current.push(
                chars
                    .next_if(|&(_, next)| matches!(next, ';' | '\\'))
                    .map_or(ch, |(_, next)| next),
            ),
            _ => current.push(ch),
        }
    }
    items.push(current.trim().to_owned());
    (items, start)
}

pub fn named_relationship(words: &str) -> Option<(&str, &str)> {
    let words = words.trim();
    let (at, inside) = link_spans(words, "[[").next()?;
    let (name, link) = words.split_at(at.start);
    let name = name.trim();
    (!name.is_empty()
        && at.end == words.len()
        && !inside.contains(['[', ']', '\n'])
        && !LinkText::of(inside).name.is_empty())
    .then_some((name, link))
}

/// One relationship of a note as the DM reads it: its word, and the note that its link names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Related {
    pub word: String,
    /// The name of the note. A relationship without a link has none.
    pub name: String,
    pub to: Option<usize>,
    /// The choice, when several notes have the name.
    pub several: Option<crate::lookup::card::Destination>,
    /// The words in the file, which tell this relationship from the others.
    pub held: String,
}

impl Related {
    pub fn title(&self) -> String {
        [&*self.word, &*self.name].join(" ").trim().to_owned()
    }

    pub(super) fn titles(words: &str, index: &crate::lookup::ContentIndex) -> String {
        list_items(words)
            .iter()
            .map(|held| Self::read(held, index).title())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn read(held: &str, index: &crate::lookup::ContentIndex) -> Self {
        let whole = held.trim();
        let link = Inside::whole(whole).is_some();
        let (word, link) = named_relationship(whole).unwrap_or(match link {
            true => ("", whole),
            false => (whole, ""),
        });
        let to = index.named_relationship_target(link);
        let shown = to.map(|at| index.shown_name(at));
        Related {
            word: word.to_owned(),
            name: shown.unwrap_or_else(|| super::link_name(&link.into(), "")),
            to,
            several: index.name_choice(&link.into()),
            held: held.to_owned(),
        }
    }
}

pub fn relationships(entry: &Entry, index: &crate::lookup::ContentIndex) -> Vec<Related> {
    let values = world_field(entry, "relationships").map(splat::content::formats::one_or_many);
    values
        .into_iter()
        .flatten()
        .map(|held| Related::read(held, index))
        .collect()
}

pub fn image_target(entry: &Entry) -> Option<&str> {
    let words = world_field(entry, "image")?.as_str()?.trim();
    let link = Inside::whole(words.strip_prefix('!').unwrap_or(words));
    let target = link.unwrap_or(Inside::of(words)).target.trim();
    (!target.is_empty()).then_some(target)
}

pub fn is_link_list(key: &str) -> bool {
    splat::content::formats::WORLD_LISTS.contains(&key)
}

pub fn link_values<'a>(entry: &'a Entry, key: &str) -> &'a [Value] {
    world_field(entry, key)
        .and_then(Value::as_sequence)
        .map_or(&[], Vec::as_slice)
}

/// Why Splat cannot change a value: it cannot read what the file holds.
pub fn unread(entry: &Entry, key: &str) -> Option<String> {
    let flag = splat::content::formats::unread_world(entry, key)?;
    Some(format!(
        "{} Correct it in Obsidian first.",
        flag.short_message()
    ))
}

macro_rules! link_fields {
    ($($key:literal => $label:literal, $inverse:literal, $suggested:ident,)+) => {
        pub const EXTRA_LINKS: &[&str] = &[$($key,)+];
        pub(super) const CREATION_FIELDS: &[&str] = &["in", "home", "part_of", $($key,)+];
        pub fn field_creation(key: &str) -> Option<WorldDefinition> {
            Some(match key {
                "in" | "home" => WorldDefinition::LOCATION,
                "part_of" => WorldDefinition::ORGANIZATION,
                $($key => WorldDefinition::$suggested,)+
                _ => return None,
            })
        }
        pub(super) fn inverse_label(key: &str) -> &'static str {
            match key {
                $($key => $inverse,)+
                _ => "Related note",
            }
        }
        pub fn link_label(key: &str, kind: &WorldType) -> &'static str {
            if let Some(own) = splat::content::formats::own_label(key, kind.as_str()) {
                return own;
            }
            match key {
                "creature" => "Stat block",
                "home" => "Home base",
                "part_of" => "Part of",
                $($key => $label,)+
                _ => "Relationship",
            }
        }
    }
}

link_fields! {
    "controlled_by" => "Controlled by", "Controls", ORGANIZATION,
    "connected_locations" => "Connected locations", "Connected location", LOCATION,
    "leader" => "Leader", "Leads", NPC,
    "allies" => "Allies", "Ally", ORGANIZATION,
    "rivals" => "Rivals", "Rival", ORGANIZATION,
    "territory" => "Territory", "Territory of", LOCATION,
    "participants" => "Participants", "Participated in", NPC,
    "caused_by" => "Caused by", "Caused", EVENT,
    "related_storyline" => "Related storyline", "Event in this storyline", STORYLINE,
    "quest_giver" => "Quest giver", "Gave this quest", NPC,
    "involved_parties" => "Involved parties", "Involved in", ORGANIZATION,
    "relevant_locations" => "Relevant locations", "Location for", LOCATION,
    "parent_storyline" => "Parent storyline", "Child storyline", STORYLINE,
}

pub fn field_label(key: &str, item: &Item) -> &'static str {
    let link = || link_label(key, &world_type(&item.entry));
    InlineField::of_key(key).map_or_else(link, |field| field.label(item))
}
