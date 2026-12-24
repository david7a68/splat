//! A campaign canvas owns placements and hand-drawn arrows. World owns the
//! notes. Only a checked write installs a new layout.
use crate::design::memo::{Revised, Revision};
use serde::Deserialize;
use serde_json::{
    Value, json,
    value::{RawValue, to_raw_value},
};
use splat_campaign::changes::Receipt;
use splat_campaign::file_batch::{Change, FileAct, Print, Refusal};
use splat_content::file_fault::FileFault;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use uuid::Uuid;

pub use crate::world::canvas::list;
use crate::world::canvas::{path, relative};

/// A JSON Canvas node ID is local to the file. A typed World note can
/// additionally identify itself if another file takes its former path.
#[derive(Clone, Debug, Deserialize)]
pub struct Card {
    pub id: String,
    #[serde(default)]
    pub file: String,
    #[serde(default, deserialize_with = "optional")]
    pub color: Option<String>,
    #[serde(skip)]
    pub content: Content,
    #[serde(default, rename = "splatNoteId", deserialize_with = "optional")]
    pub note_id: Option<Uuid>,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Only an entire Markdown file opens in the World editor.
#[derive(Clone, Debug, Default)]
pub enum Content {
    #[default]
    Note,
    Text(String),
    Link(String),
    Group {
        label: String,
        background: Option<String>,
    },
    Image,
    Other(String),
}

/// Both cards and arrows take the six JSON Canvas colours or the author’s own RGB.
pub const COLORS: [(&str, &str, &str); 6] = [
    ("1", "Red", "fb464c"),
    ("2", "Orange", "e9973f"),
    ("3", "Yellow", "e0de71"),
    ("4", "Green", "44cf6e"),
    ("5", "Cyan", "53dfdd"),
    ("6", "Purple", "a882ff"),
];

fn color(value: &str) -> Option<crate::design::Color> {
    let hex = COLORS
        .iter()
        .find(|c| c.0 == value)
        .map(|c| c.2)
        .or_else(|| value.strip_prefix('#').filter(|rgb| rgb.len() == 6))?;
    u32::from_str_radix(hex, 16).ok().map(crate::design::Color)
}

impl Card {
    pub fn note_name(&self) -> Option<&str> {
        let Content::Text(words) = &self.content else {
            return None;
        };
        let first = words.split(['\r', '\n']).next().unwrap_or_default();
        Some(crate::note_draft::headings::heading_of(first).map_or(first.trim(), |(_, name)| name))
    }

    pub fn color(&self) -> Option<crate::design::Color> {
        color(self.color.as_deref()?)
    }

    pub fn note(&self) -> bool {
        matches!(self.content, Content::Note)
    }

    pub fn editable(&self) -> bool {
        matches!(self.content, Content::Note | Content::Text(_))
    }

    pub fn caption(&self) -> &str {
        match &self.content {
            Content::Note | Content::Image => &self.file,
            Content::Group { label, .. } => label,
            Content::Text(text) => text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Text"),
            Content::Link(url) | Content::Other(url) => url,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Edge {
    pub id: String,
    #[serde(rename = "fromNode")]
    pub from: String,
    #[serde(rename = "toNode")]
    pub to: String,
    #[serde(default, deserialize_with = "optional")]
    pub label: String,
    #[serde(default, rename = "fromSide", deserialize_with = "optional")]
    pub from_side: Option<Side>,
    #[serde(default, rename = "toSide", deserialize_with = "optional")]
    pub to_side: Option<Side>,
    #[serde(default, rename = "toEnd", deserialize_with = "optional")]
    pub to_end: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    color: Option<String>,
}

impl Edge {
    pub fn color(&self) -> Option<crate::design::Color> {
        color(self.color.as_deref()?)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    /// Prefer the axis with more open space between the two cards.
    pub fn facing(dx: f32, dy: f32, widths: f32, heights: f32) -> Self {
        if dx.abs() - widths / 2. >= dy.abs() - heights / 2. {
            if dx < 0. { Self::Left } else { Self::Right }
        } else if dy < 0. {
            Self::Top
        } else {
            Self::Bottom
        }
    }
}

/// Bad optional metadata stays in the source and does not prevent reading the card.
pub(crate) fn optional<
    'de,
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
>(
    d: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

type Fields = BTreeMap<String, Box<RawValue>>;

fn fields(bytes: &[u8]) -> serde_json::Result<Fields> {
    // Collecting straight into a map would discard all but the last copy of a field.
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = Fields;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a canvas object")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut fields = BTreeMap::new();
            while let Some(key) = map.next_key::<String>()? {
                if fields.contains_key(&key) {
                    return Err(serde::de::Error::custom(format!(
                        "Duplicate field “{key}”."
                    )));
                }
                fields.insert(key, map.next_value()?);
            }
            Ok(fields)
        }
    }
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let fields = serde::Deserializer::deserialize_map(&mut reader, Unique)?;
    reader.end()?;
    Ok(fields)
}

#[derive(Clone)]
struct Item {
    value: Value,
    raw: Box<RawValue>,
}

impl std::ops::Deref for Item {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.value
    }
}

impl Item {
    fn new(value: Value) -> Self {
        Self {
            raw: to_raw_value(&value).expect("JSON value"),
            value,
        }
    }

    fn read(raw: Box<RawValue>) -> serde_json::Result<Self> {
        let mut value = serde_json::Map::new();
        for (key, field) in fields(raw.get().as_bytes())? {
            value.insert(key, serde_json::from_str(field.get())?);
        }
        Ok(Self {
            value: Value::Object(value),
            raw,
        })
    }

    // Keep the source of fields that a move, label or reconnect did not change.
    fn edit(&mut self, change: impl FnOnce(&mut Value)) {
        let mut value = self.value.clone();
        change(&mut value);
        let mut raw = fields(self.raw.get().as_bytes()).expect("a parsed item");
        raw.retain(|key, _| value.get(key).is_some());
        for (key, field) in value.as_object().expect("an item") {
            if self.value.get(key) != Some(field) {
                raw.insert(key.clone(), to_raw_value(field).expect("JSON value"));
            }
        }
        self.raw = to_raw_value(&raw).expect("JSON fields");
        self.value = value;
    }
}

#[derive(Clone, Default)]
struct Document {
    nodes: Vec<Item>,
    edges: Vec<Item>,
    extra: Fields,
}

impl Document {
    fn parse(path: &str, text: &str) -> Result<Self, String> {
        Self::read(text.as_bytes()).map_err(|error| format!("Cannot read {path}. {error}"))
    }

    fn read(bytes: &[u8]) -> serde_json::Result<Self> {
        let mut extra = fields(bytes)?;
        let mut items = |key: &str| -> serde_json::Result<Vec<Item>> {
            let Some(array) = extra.remove(key) else {
                return Ok(Vec::new());
            };
            let raw: Vec<Box<RawValue>> = serde_json::from_str(array.get())?;
            raw.into_iter().map(Item::read).collect()
        };
        Ok(Self {
            nodes: items("nodes")?,
            edges: items("edges")?,
            extra,
        })
    }

    fn text(&self) -> Result<String, String> {
        let mut fields = self.extra.clone();
        for (key, items) in [("nodes", &self.nodes), ("edges", &self.edges)] {
            let raw: Vec<_> = items.iter().map(|item| &item.raw).collect();
            fields.insert(key.into(), to_raw_value(&raw).expect("JSON items"));
        }
        serde_json::to_string_pretty(&fields)
            .map(|text| text + "\n")
            .map_err(|error| format!("Cannot save the canvas. {error}"))
    }
}

/// A card's act, while its canvas can undo it: its bytes are the whole canvas, twice.
#[derive(Clone)]
pub struct Placement(Weak<FileAct>);

impl Placement {
    pub(crate) fn current(&self) -> Option<Arc<FileAct>> {
        // A later move can have been undone. check_cards compares the path and
        // all the bytes before taking the placement back with its note.
        self.0.upgrade()
    }
}

pub(crate) fn stamps(root: &Path) -> Result<Vec<(String, crate::world::Stamp)>, String> {
    list(root)?
        .into_iter()
        .map(|name| {
            let path = relative(&name)?;
            let stamp = crate::world::Stamp::of(&root.join(&path))
                .ok_or_else(|| format!("Cannot check {path}. The note stays."))?;
            Ok((path, stamp))
        })
        .collect()
}

/// Broken JSON can still contain intact file names. Decode each string with the
/// JSON reader so escaped separators and Unicode count too. A broken string or
/// a stray escape leaves the reference uncertain, so keep the note.
pub(crate) fn may_reference(
    mut text: &str,
    file: Option<&str>,
    id: Uuid,
    linked: impl Fn(&str) -> bool,
) -> bool {
    loop {
        let (plain, rest) = text.split_at(text.find('"').unwrap_or(text.len()));
        if file.is_some_and(|file| plain.contains(file))
            || plain.contains('\\')
            || plain
                .split(['{', '}', '[', ']', ':', ','])
                .any(|part| Uuid::parse_str(part.trim()).ok() == Some(id))
        {
            return true;
        }
        if rest.is_empty() {
            return false;
        }
        let mut strings = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let Some(Ok(value)) = strings.next() else {
            return true;
        };
        if file.is_some_and(|file| value == file)
            || Uuid::parse_str(&value).ok() == Some(id)
            || linked(&value)
        {
            return true;
        }
        text = &rest[strings.byte_offset()..];
    }
}

/// A conversion also holds the Markdown file, in the opposite order after Undo.
pub fn board_changes(act: &FileAct) -> impl Iterator<Item = &Change> {
    act.files()
        .iter()
        .filter(|f| !splat::content::is_note_file(&f.path))
}

/// A second reference blocks deletion. Only the single, unchanged placement
/// added with this note may go back in the same batch as the note.
pub(crate) fn check_removal(
    root: &Path,
    target: &crate::world::files::Target,
    boards: &[(String, crate::world::Stamp)],
    original: Option<Arc<FileAct>>,
) -> Result<Option<Change>, String> {
    check_cards(root, target.id, Some(target), original, boards)
}

/// Restoring a plain file retires its typed ID. A path-only card still opens it.
pub(crate) fn check_retired_id(root: &Path, id: Uuid) -> Result<(), String> {
    check_cards(root, id, None, None, &stamps(root)?).map(|_| ())
}

fn check_cards(
    root: &Path,
    id: Uuid,
    target: Option<&crate::world::files::Target>,
    original: Option<Arc<FileAct>>,
    boards: &[(String, crate::world::Stamp)],
) -> Result<Option<Change>, String> {
    let uses = |node: &Value| {
        let typed = Uuid::deserialize(&node["splatNoteId"]).ok();
        let by_id = typed == Some(id);
        node["type"] == "file"
            && match target {
                Some(t) => node["file"] == t.path && (typed.is_none() || by_id),
                None => by_id,
            }
    };
    let mut restore = None;
    for (path, _) in boards {
        let bytes = crate::world::file_fault::read_note(root, path)?;
        let linked = |words: &str| target.is_some_and(|t| t.linked(path, words));
        let document = match Document::parse(path, &bytes) {
            Ok(document) => document,
            Err(_) if !may_reference(&bytes, target.map(|t| t.path.as_str()), id, linked) => {
                continue;
            }
            Err(why) => return Err(why),
        };
        // Text cards survive even when Undo takes back its own file card.
        let text =
            |node: &Item| node["type"] == "text" && node["text"].as_str().is_some_and(linked);
        if document.nodes.iter().any(text) {
            return Err(format!("{path} links to this note. Remove the link first."));
        }
        let count = document.nodes.iter().filter(|node| uses(node)).count();
        if count == 0 {
            continue;
        }
        if count == 1
            && let Some(act) = &original
            && let Some(added) = board_changes(act).next()
            && added.path == root.join(path)
            && added.after.as_deref() == Some(bytes.as_bytes())
        {
            restore = Some(Change {
                path: added.path.clone(),
                before: Some(bytes.into_bytes()),
                after: added.before.clone(),
            });
        } else {
            return Err(format!("{path} uses this note. Remove its card first."));
        }
    }
    Ok(restore)
}

fn note_path(file: &str) -> bool {
    file.split('/').all(|part| !matches!(part, "" | "." | ".."))
        && !file.contains('\\')
        && Path::new(file)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

#[derive(Default)]
struct Layout {
    document: Document,
    cards: Vec<Card>,
    positions: HashMap<String, usize>,
    placements: HashMap<String, Vec<usize>>,
    edges: Vec<Edge>,
}

impl Layout {
    fn read(name: &str, bytes: &[u8]) -> Result<Self, String> {
        let document = Document::read(bytes).map_err(|error| error.to_string());
        let layout = document.and_then(Self::of);
        layout.map_err(|why| format!("Cannot read {name}.canvas. {why}"))
    }

    fn of(document: Document) -> Result<Self, String> {
        for items in [&document.nodes, &document.edges] {
            let mut ids = HashSet::new();
            for item in items {
                let id = item["id"].as_str().ok_or("An item needs a text ID.")?;
                if !ids.insert(id) {
                    return Err(format!("Several items have the ID “{id}”."));
                }
            }
        }
        let mut layout = Self::default();
        for node in &document.nodes {
            let words = |key: &str| node[key].as_str().unwrap_or_default();
            let mut card = match Card::deserialize(&node.value) {
                Ok(card) => card,
                Err(error)
                    if node["type"] == "file" && node["file"].as_str().is_some_and(note_path) =>
                {
                    return Err(format!("Card {}. {error}", node["id"]));
                }
                Err(_) => continue,
            };
            card.content = match words("type") {
                "file" if !words("subpath").is_empty() => {
                    Content::Other(format!("{}{}", card.file, words("subpath")))
                }
                "file" if note_path(&card.file) => Content::Note,
                "file" if crate::world::is_image(&card.file) => Content::Image,
                "file" => Content::Other(card.file.clone()),
                "text" if node["text"].is_string() => Content::Text(words("text").to_owned()),
                "link" => Content::Link(words("url").to_owned()),
                "group" => Content::Group {
                    label: words("label").to_owned(),
                    background: node["background"].as_str().map(str::to_owned),
                },
                kind => Content::Other(kind.to_owned()),
            };
            if card.width <= 0 || card.height <= 0 {
                if !card.note() {
                    continue;
                }
                let file = card.file;
                return Err(format!("Card “{file}” needs a positive width and height."));
            }
            let at = layout.cards.len();
            layout.positions.insert(card.id.clone(), at);
            if card.note() {
                layout
                    .placements
                    .entry(card.file.clone())
                    .or_default()
                    .push(at);
            }
            layout.cards.push(card);
        }
        for raw in &document.edges {
            let edge = Edge::deserialize(&raw.value)
                .map_err(|error| format!("Arrow {}. {error}", raw["id"]))?;
            if [&edge.from, &edge.to]
                .into_iter()
                .all(|id| layout.positions.contains_key(id))
            {
                layout.edges.push(edge);
            }
        }
        layout.document = document;
        Ok(layout)
    }
}

pub struct Wrote {
    pub act: Arc<FileAct>,
    pub words: String,
    pub undo: String,
}

/// A visit to one text node. Keep the draft across a restart, but only this
/// campaign visit can undo the writes that have already reached the file.
#[derive(serde::Serialize, Deserialize)]
pub struct TextCard {
    pub board: String,
    pub id: String,
    pub at: Option<(i32, i32)>,
    pub words: String,
    base: Print,
    #[serde(skip)]
    pub wrote: Option<Wrote>,
}

impl TextCard {
    pub fn new(board: &Board, at: (i32, i32), words: String) -> Self {
        Self {
            board: board.name.clone(),
            id: crate::hermetic::new_uuid().simple().to_string(),
            at: Some(at),
            words,
            base: Print::of(&board.bytes),
            wrote: None,
        }
    }

    pub fn open(board: &Board, id: &str) -> Option<Self> {
        let Content::Text(words) = &board.card(id)?.content else {
            return None;
        };
        Some(Self {
            board: board.name.clone(),
            id: id.to_owned(),
            at: None,
            words: words.clone(),
            base: Print::of(&board.bytes),
            wrote: None,
        })
    }

    pub fn current(&self, board: &Board) -> bool {
        self.board == board.name && self.base == Print::of(&board.bytes)
    }

    pub fn save(&mut self, board: &mut Board, (width, height): (i32, i32)) -> Result<(), String> {
        if !self.current(board) {
            return Err(Refusal::Changed.words(&board.path));
        }
        let id = &self.id;
        let words = &self.words;
        if self.at.is_some()
            && words.is_empty()
            && (self.wrote.is_some() || board.card(id).is_none())
        {
            if let Some(first) = &self.wrote {
                first.act.undo()?;
                self.wrote = None;
                board.refresh()?;
                self.base = Print::of(&board.bytes);
            }
            return Ok(());
        }
        match (board.card(id), self.at) {
            (None, Some((x, y))) => board.change(("Added", "add"), "text card", |doc| {
                doc.nodes.push(Item::new(json!({
                    "type": "text", "id": id, "text": words, "x": x, "y": y,
                    "width": width, "height": height
                })));
            })?,
            (
                Some(Card {
                    content: Content::Text(old),
                    ..
                }),
                _,
            ) => {
                if old == words {
                    return splat_campaign::file_batch::holds(&board.path, Some(&board.bytes))
                        .map_err(|why| why.words(&board.path));
                }
                board.change(("Edited", "edit"), "text card", |doc| {
                    item(&mut doc.nodes, id).edit(|node| {
                        node["text"] = json!(words);
                        node["height"] = height.into();
                    });
                })?;
            }
            _ => {
                return Err(format!(
                    "The text card is missing from {}.canvas.",
                    self.board
                ));
            }
        }
        self.base = Print::of(&board.bytes);
        // Keep the start of this visit, even after several automatic saves.
        if let Some(first) = &mut self.wrote {
            let before = first.act.files()[0].before.clone();
            first.act = Arc::new(FileAct::completed(vec![Change {
                path: board.path.clone(),
                before,
                after: Some(board.bytes.clone()),
            }]));
            board.wrote = None;
        } else {
            self.wrote = board.wrote.take();
        }
        Ok(())
    }
}

pub struct Board {
    name: String,
    path: PathBuf,
    bytes: Vec<u8>,
    receipt: Receipt,
    layout: Revised<Layout>,
    pub wrote: Option<Wrote>,
}

impl Board {
    pub fn open(root: &Path, name: &str) -> Result<Self, String> {
        let mut board = Self::empty(root, name)?;
        board.refresh()?;
        Ok(board)
    }

    fn valid_name(name: &str) -> Result<&str, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Type a canvas name.".into());
        }
        if let Some(c) = name
            .chars()
            .find(|&c| crate::session_notes::FORBIDDEN_IN_FILE.contains(c))
        {
            return Err(format!("{c} cannot be in a name."));
        }
        if crate::session_notes::file_safe(name) != name {
            return Err("Use one space between words.".into());
        }
        if name.chars().any(char::is_control) {
            return Err("A control character cannot be in a name.".into());
        }
        Ok(name)
    }

    fn name_error(path: &Path, name: &str, why: String) -> String {
        if why == Refusal::Exists.words(path) {
            format!("You already have a canvas named {name}.")
        } else {
            why
        }
    }

    pub fn create(root: &Path, name: &str) -> Result<Self, String> {
        let mut board = Self::empty(root, Self::valid_name(name)?)?;
        board
            .save(
                None,
                Layout::default(),
                ("Created", "create"),
                &format!("canvas “{}”", board.name),
                None,
            )
            .map_err(|why| Self::name_error(&board.path, &board.name, why))?;
        Ok(board)
    }

    fn empty(root: &Path, name: &str) -> Result<Self, String> {
        let path = path(root, name)?;
        Ok(Self {
            name: name.to_owned(),
            receipt: Receipt::watch(&path),
            path,
            bytes: Vec::new(),
            layout: Revised::default(),
            wrote: None,
        })
    }

    /// A campaign can move while this tab is parked. Its next read and write
    /// must use the new folder, also for tabs that are still in the background.
    pub fn follow_folder(&mut self, root: &Path) {
        let here = path(root, &self.name).expect("an open canvas has a valid file name");
        if here != self.path {
            self.path = here;
            self.receipt = Receipt::watch(&self.path);
        }
    }

    /// Read the file again. A failed read leaves the last good layout, whose bytes still guard
    /// the next edit. The answer says whether the file changed.
    pub fn refresh(&mut self) -> Result<bool, String> {
        self.receipt = Receipt::watch(&self.path);
        let bytes =
            fs::read(&self.path).map_err(|error| FileFault::read(&self.path, &error).message())?;
        if bytes == self.bytes && !bytes.is_empty() {
            return Ok(false);
        }
        self.layout = Revised::new(Layout::read(&self.name, &bytes)?);
        self.bytes = bytes;
        Ok(true)
    }

    /// Another part of Splat (a rename in World) can write this file. One check for each frame:
    /// only a completed write causes a read.
    pub fn follow_write(&mut self) -> Result<bool, String> {
        if self.receipt.ended() {
            self.refresh()
        } else {
            Ok(false)
        }
    }

    pub fn put_back(&mut self, path: &Path) -> Result<bool, String> {
        path.clone_into(&mut self.path);
        self.name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.refresh()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn placement_undo(&self) -> Option<Placement> {
        Some(Placement(Arc::downgrade(&self.wrote.as_ref()?.act)))
    }

    pub fn revision(&self) -> Revision {
        self.layout.revision()
    }

    pub fn cards(&self) -> &[Card] {
        &self.layout.cards
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        Some(&self.layout.cards[self.card_index(id)?])
    }

    pub fn card_index(&self, id: &str) -> Option<usize> {
        self.layout.positions.get(id).copied()
    }

    pub fn edges(&self) -> &[Edge] {
        &self.layout.edges
    }

    pub fn edge(&self, id: &str) -> Option<&Edge> {
        self.layout.edges.iter().find(|edge| edge.id == id)
    }

    /// A file card with no ID follows its path. A typed card also has to match the note there.
    pub fn placement(&self, file: &str, note: Uuid) -> Option<&Card> {
        let mut cards = self
            .layout
            .placements
            .get(file)?
            .iter()
            .map(|at| &self.layout.cards[*at]);
        cards.find(|card| card.note_id.is_none_or(|id| id == note))
    }

    pub fn warning(&self) -> Option<&'static str> {
        let file = &self.layout.document;
        (file.nodes.len() != self.cards().len() || file.edges.len() != self.edges().len())
            .then_some("This canvas has items Splat keeps but cannot show.")
    }

    fn record(&mut self, act: FileAct, (did, verb): (&str, &str), object: &str) {
        self.receipt = Receipt::watch(&self.path);
        self.wrote = Some(Wrote {
            act: Arc::new(act),
            words: format!("{did} {object}."),
            undo: format!("Undo {verb} {object}"),
        });
    }

    /// Move the exact bytes, including fields that Splat does not display.
    pub fn rename(&mut self, name: &str) -> Result<(), String> {
        let name = Self::valid_name(name)?;
        if name == self.name {
            return Ok(());
        }
        let to = self.path.with_file_name(format!("{name}.canvas"));
        let made = Change {
            path: to.clone(),
            before: None,
            after: Some(self.bytes.clone()),
        };
        let act = FileAct::write(vec![made, self.removal()])
            .map_err(|why| Self::name_error(&to, name, why))?;
        self.name = name.to_owned();
        self.path = to;
        self.record(act, ("Renamed", "rename"), &format!("“{name}”"));
        Ok(())
    }

    fn removal(&self) -> Change {
        Change {
            path: self.path.clone(),
            before: Some(self.bytes.clone()),
            after: None,
        }
    }

    pub fn remove(&mut self) -> Result<(), String> {
        let act = FileAct::write(vec![self.removal()])?;
        self.record(act, ("Removed", "remove"), &format!("“{}”", self.name));
        Ok(())
    }

    fn save(
        &mut self,
        before: Option<Vec<u8>>,
        layout: Layout,
        verb: (&str, &str),
        object: &str,
        note: Option<Change>,
    ) -> Result<(), String> {
        let bytes = layout.document.text()?.into_bytes();
        let after = Some(bytes.clone());
        let board = Change {
            path: self.path.clone(),
            before,
            after,
        };
        let act = FileAct::write(note.into_iter().chain([board]).collect())?;
        self.record(act, verb, object);
        self.layout = Revised::new(layout);
        self.bytes = bytes;
        Ok(())
    }

    fn change(
        &mut self,
        verb: (&str, &str),
        object: &str,
        edit: impl FnOnce(&mut Document),
    ) -> Result<(), String> {
        let mut document = self.layout.document.clone();
        edit(&mut document);
        let before = Some(self.bytes.clone());
        self.save(before, Layout::of(document)?, verb, object, None)
    }

    pub(crate) fn convert(&mut self, id: &str, file: &str, note: Change) -> Result<(), String> {
        let mut document = self.layout.document.clone();
        item(&mut document.nodes, id).edit(|node| {
            node["type"] = "file".into();
            node.as_object_mut().unwrap().remove("text");
            link(node, file, None);
        });
        let layout = Layout::of(document)?;
        if !layout.cards[layout.positions[id]].note() {
            return Err("The card cannot hold a whole note.".into());
        }
        self.save(
            Some(self.bytes.clone()),
            layout,
            ("Created", "create"),
            crate::world::files::path_and_stem(file).1,
            Some(note),
        )
    }

    pub fn add(
        &mut self,
        file: &str,
        note_id: Option<Uuid>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<String, String> {
        self.place(file, note_id, (x, y), (width, height), None)
    }

    pub fn place(
        &mut self,
        file: &str,
        note_id: Option<Uuid>,
        (x, y): (i32, i32),
        (width, height): (i32, i32),
        from: Option<(&str, Side)>,
    ) -> Result<String, String> {
        let id = crate::hermetic::new_uuid().simple().to_string();
        let mut node = json!({
            "type": "file", "id": id, "x": x, "y": y, "width": width, "height": height
        });
        check_note(file)?;
        link(&mut node, file, note_id);
        let edge = from
            .map(|(from, side)| self.arrow(from, &id, "", Some(side), (x, y, width, height)))
            .transpose()?;
        let object = if edge.is_some() {
            "card and arrow"
        } else {
            "card"
        };
        self.change(("Added", "add"), object, |file| {
            file.nodes.push(Item::new(node));
            file.edges.extend(edge);
        })?;
        if from.is_some()
            && let Some(wrote) = &mut self.wrote
        {
            wrote.words = format!("Added card and arrow. Undo keeps {file}.");
        }
        Ok(id)
    }

    fn require(&self, id: &str) -> Result<&Card, String> {
        self.card(id)
            .filter(|card| card.editable())
            .ok_or_else(|| "Choose a card on this canvas.".into())
    }

    pub fn set_color(&mut self, id: &str, code: Option<&str>) -> Result<(), String> {
        let card = self.card(id).ok_or("Choose a card on this canvas.")?;
        if card.color.as_deref() == code {
            return Ok(());
        }
        self.change(("Changed", "change"), "card colour", |file| {
            item(&mut file.nodes, id).edit(|node| match code {
                Some(value) => node["color"] = value.into(),
                None => {
                    node.as_object_mut().unwrap().remove("color");
                }
            });
        })
    }

    pub fn resize(&mut self, id: &str, size: (i32, i32)) -> Result<(), String> {
        let card = self.require(id)?;
        if size == (card.width, card.height) {
            return Ok(());
        }
        self.change(("Resized", "resize"), "card", |file| {
            item(&mut file.nodes, id).edit(|node| {
                node["width"] = size.0.into();
                node["height"] = size.1.into();
            });
        })
    }

    pub fn move_card(&mut self, id: &str, x: i32, y: i32) -> Result<(), String> {
        self.move_cards(&BTreeMap::from([(id.to_owned(), (x, y))]))
    }

    pub fn move_cards(&mut self, positions: &BTreeMap<String, (i32, i32)>) -> Result<(), String> {
        let mut changed = false;
        for (id, pos) in positions {
            let card = self.require(id)?;
            changed |= (card.x, card.y) != *pos;
        }
        if !changed {
            return Ok(());
        }
        let object = match positions.len() {
            1 => "card".to_owned(),
            n => format!("{n} cards"),
        };
        self.change(("Moved", "move"), &object, |document| {
            for node in &mut document.nodes {
                if let Some(&(x, y)) = node["id"].as_str().and_then(|id| positions.get(id)) {
                    node.edit(|node| (node["x"], node["y"]) = (x.into(), y.into()));
                }
            }
        })
    }

    pub fn reconnect(&mut self, id: &str, file: &str, note_id: Option<Uuid>) -> Result<(), String> {
        self.card(id)
            .filter(|card| card.note())
            .ok_or("Choose a note card on this canvas.")?;
        check_note(file)?;
        self.change(("Changed", "change to"), "card", |document| {
            item(&mut document.nodes, id).edit(|node| link(node, file, note_id));
        })
    }

    pub fn remove_card(&mut self, id: &str) -> Result<usize, String> {
        self.remove_cards(&HashSet::from([id.to_owned()]))
    }

    pub fn remove_cards(&mut self, ids: &HashSet<String>) -> Result<usize, String> {
        for id in ids {
            self.require(id)?;
        }
        let chosen = |id: &Value| id.as_str().is_some_and(|name| ids.contains(name));
        let before = self.layout.document.edges.len();
        self.change(("Removed", "remove"), "card", |document| {
            document.nodes.retain(|node| !chosen(&node["id"]));
            document
                .edges
                .retain(|edge| !chosen(&edge["fromNode"]) && !chosen(&edge["toNode"]));
        })?;
        Ok(before - self.layout.document.edges.len())
    }

    pub fn connect(&mut self, from: &str, to: &str, label: &str) -> Result<(), String> {
        self.connect_from(from, to, label, None)
    }

    fn arrow(
        &self,
        from: &str,
        to: &str,
        label: &str,
        side: Option<Side>,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> Result<Item, String> {
        let card = self.require(from)?;
        let delta = |at: i32, size: i32, dest: i32, span: i32| {
            (dest as f32 - at as f32) + (span as f32 - size as f32) / 2.
        };
        let dx = delta(card.x, card.width, x, width);
        let dy = delta(card.y, card.height, y, height);
        let widths = width as f32 + card.width as f32;
        let heights = height as f32 + card.height as f32;
        let start = side.unwrap_or_else(|| Side::facing(dx, dy, widths, heights));
        let end = Side::facing(-dx, -dy, widths, heights);
        let id = crate::hermetic::new_uuid().simple().to_string();
        Ok(Item::new(json!({
            "id": id, "fromNode": from, "fromSide": start,
            "toNode": to, "toSide": end, "label": label
        })))
    }

    pub fn connect_from(
        &mut self,
        from: &str,
        to: &str,
        label: &str,
        side: Option<Side>,
    ) -> Result<(), String> {
        let dest = self.card(to).ok_or("Choose a card on this canvas.")?;
        let edge = self.arrow(
            from,
            to,
            label,
            side,
            (dest.x, dest.y, dest.width, dest.height),
        )?;
        self.change(("Added", "add"), "arrow", |file| file.edges.push(edge))
    }

    pub fn label(&mut self, id: &str, label: &str) -> Result<(), String> {
        let edge = self
            .edge(id)
            .ok_or("The arrow is no longer on this canvas.")?;
        if edge.label == label {
            return Ok(());
        }
        self.change(("Changed", "change to"), "arrow label", |document| {
            item(&mut document.edges, id).edit(|edge| edge["label"] = label.into());
        })
    }

    pub fn remove_edge(&mut self, id: &str) -> Result<(), String> {
        self.edge(id).ok_or("Choose an arrow on this canvas.")?;
        self.change(("Removed", "remove"), "arrow", |document| {
            document.edges.retain(|edge| edge["id"] != id);
        })
    }
}

fn check_note(file: &str) -> Result<(), String> {
    let why = "Choose a Markdown note in this campaign.";
    note_path(file).then_some(()).ok_or_else(|| why.into())
}

/// The callers looked the ID up in the layout of this same document.
fn item<'a>(items: &'a mut [Item], id: &str) -> &'a mut Item {
    let mut items = items.iter_mut();
    items.find(|item| item["id"] == id).expect("a drawn item")
}

fn link(node: &mut Value, file: &str, note_id: Option<Uuid>) {
    node["file"] = file.into();
    if let Some(id) = note_id {
        node["splatNoteId"] = id.to_string().into();
    } else if let Some(fields) = node.as_object_mut() {
        fields.retain(|key, _| key != "splatNoteId");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use splat_campaign::file_batch::outside;

    #[test]
    fn reconnect_keeps_the_other_data_and_undo_restores_exact_bytes() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create(root.path(), "River").unwrap();
        let before = r#"{
          "nodes":[
            { "id" : "map", "type":"text","text":"At high tide","x":0,"y":0,"width":80,"height":64},
            {"id":"a","type":"file","file":"Gone.md","x":-42,"y":24,"width":200,"height":150,
             "custom":{ "count" : 1.00 }, "color":"4","splatNoteId":"6cebc32d-4aa5-4f31-94f4-e417831f0b7d"},
            {"id":"b","type":"file","file":"Quay.md","x":240,"y":24,"width":190,"height":155}
          ],
          "edges":[{"id":"ab","fromNode":"a","fromSide":"right","toNode":"b"}],
          "other":{"text":"Keep the order"}
        }"#;
        outside::write(&board.path, before).unwrap();
        board.refresh().unwrap();
        let mut open = Board::open(root.path(), "River").unwrap();
        board.reconnect("a", "Places/Bank.md", None).unwrap();
        open.follow_write().unwrap();
        assert_eq!(open.card("a").unwrap().file, "Places/Bank.md");
        let mut expected: Value = serde_json::from_str(before).unwrap();
        expected["nodes"][1]["file"] = "Places/Bank.md".into();
        expected["nodes"][1]
            .as_object_mut()
            .unwrap()
            .remove("splatNoteId");
        let saved = fs::read_to_string(&board.path).unwrap();
        let after: Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            after, expected,
            "reconnecting changes only the note reference"
        );

        let raw = before
            .lines()
            .find(|line| line.contains("At high tide"))
            .unwrap()
            .trim()
            .trim_end_matches(',');
        assert!(
            saved.contains(raw) && saved.contains(r#"{ "count" : 1.00 }"#),
            "the imported text node and plug-in field keep their exact JSON"
        );
        let act = board.wrote.take().unwrap().act;
        let other = Board::create(root.path(), "Vote").unwrap();
        // A write the system refuses: the answer gives that cause and names the file, and the
        // next press works.
        use std::os::unix::fs::PermissionsExt;
        let folder = board.path.parent().unwrap().to_owned();
        let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
        mode(0o555).unwrap();
        let words = act.undo().unwrap_err();
        mode(0o755).unwrap();
        assert!(
            words.contains("ermission") && words.contains("River.canvas"),
            "{words}"
        );
        act.undo().unwrap();
        open.follow_write().unwrap();
        assert_eq!(open.card("a").unwrap().file, "Gone.md");
        assert_eq!(
            (
                fs::read(&board.path).unwrap(),
                fs::read(&other.path).unwrap()
            ),
            (before.as_bytes().to_vec(), other.bytes),
            "Undo restores the exact canvas bytes and leaves the other canvas alone"
        );
        board.refresh().unwrap();
        let mut edit = TextCard::open(&board, "map").unwrap();
        edit.save(&mut board, (80, 64)).unwrap();
        assert_eq!(fs::read(&board.path).unwrap(), before.as_bytes());
        edit.words.push_str("\nAt low tide");
        edit.save(&mut board, (80, 64)).unwrap();
        let text = board.card("map").unwrap();
        assert_eq!((text.width, text.height), (80, 64));
        assert!(board.reconnect("map", "Other.md", None).is_err());
        board.move_card("map", -6, 10).unwrap();
        board.connect("map", "a", "Here").unwrap();
        assert_eq!(board.remove_card("map").unwrap(), 1);
        board.wrote.take().unwrap().act.undo().unwrap();
        board.refresh().unwrap();
        assert_eq!(board.card("map").unwrap().x, -6);
        assert_eq!(TextCard::open(&board, "map").unwrap().words, edit.words);
    }

    #[test]
    fn unchanged_canvas_label_keeps_move() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create(root.path(), "Ferry").unwrap();
        let a = board.add("A.md", None, 0, 0, 240, 280).unwrap();
        let b = board.add("B.md", None, 300, 0, 240, 280).unwrap();
        board.connect(&a, &b, "").unwrap();
        let edge = board.edges()[0].id.clone();
        for omitted in [false, true] {
            if omitted {
                let mut doc = board.layout.document.clone();
                doc.edges[0].edit(|edge| {
                    edge.as_object_mut().unwrap().remove("label");
                });
                outside::write(&board.path, doc.text().unwrap()).unwrap();
                board.refresh().unwrap();
            }
            board.move_card(&a, 50, 50).unwrap();
            let before = fs::read(&board.path).unwrap();
            let placement = board.placement_undo().unwrap();
            let act = board.wrote.take().unwrap().act;
            let held = Arc::downgrade(&act);
            assert!(placement.current().is_some());
            board.label(&edge, "").unwrap();
            assert_eq!(
                fs::read(&board.path).unwrap(),
                before,
                "blank label is unchanged, omitted = {omitted}"
            );
            act.undo().unwrap();
            board.refresh().unwrap();
            assert_eq!(
                board.card(&a).unwrap().x,
                0,
                "Undo still moves the card, omitted = {omitted}"
            );
            drop(act);
            assert!(held.upgrade().is_none(), "a placement keeps no board");
        }
    }

    #[test]
    fn a_stale_canvas_cannot_overwrite_an_outside_edit() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create(root.path(), "Vote").unwrap();
        let edit = r#"{"nodes":[],"edges":[],"notes":"Keep my work"}"#;
        outside::write(&board.path, edit).unwrap();
        let save = board.add("Nell.md", None, 0, 0, 200, 180);
        assert_eq!(
            (
                save.is_err(),
                board.cards().len(),
                fs::read_to_string(&board.path).unwrap()
            ),
            (true, 0, edit.to_owned()),
            "a stale write leaves both layouts alone"
        );
        board.refresh().unwrap();
        let mut card = TextCard::new(&board, (10, 20), String::new());
        card.save(&mut board, (276, 100)).unwrap();
        assert_eq!(fs::read_to_string(&board.path).unwrap(), edit);
        for height in [100, 160] {
            card.words.push_str("New words. ");
            card.save(&mut board, (276, height)).unwrap();
            assert_eq!(board.card(&card.id).unwrap().height, height);
        }
        let mut recovered: TextCard =
            serde_json::from_value(serde_json::to_value(&card).unwrap()).unwrap();
        assert!(recovered.wrote.is_none());
        card.wrote.unwrap().act.undo().unwrap();
        board.refresh().unwrap();
        assert_eq!(
            fs::read_to_string(&board.path).unwrap(),
            edit,
            "Undo of both saves"
        );
        recovered.words.push_str("More");
        assert!(recovered.save(&mut board, (276, 180)).is_err());
        assert_eq!(fs::read_to_string(&board.path).unwrap(), edit);
    }

    #[test]
    fn malformed_items_name_the_canvas_and_the_fault() {
        let root = tempfile::tempdir().unwrap();
        let board = Board::create(root.path(), "Bridge").unwrap();
        for (field, text) in [
            ("nodes", r#"{"nodes":[{"id":"first"}],"nodes":[]}"#),
            ("edges", r#"{"edges":[{"id":"first"}],"edges":[]}"#),
            (
                "file",
                r#"{"nodes":[{"id":"a","file":"A.md","file":"B.md"}]}"#,
            ),
            (
                "label",
                r#"{"edges":[{"id":"ab","label":"A","label":"B"}]}"#,
            ),
        ] {
            outside::write(&board.path, text).unwrap();
            let error = Board::open(root.path(), "Bridge").err().unwrap_or_default();
            assert!(
                error.contains("Bridge.canvas")
                    && error.contains(field)
                    && fs::read_to_string(&board.path).unwrap() == text,
                "duplicate fields are refused without losing either copy: {field} {error}"
            );
        }
        for (nodes, fault) in [
            (json!([{"type":"text"}]), "text ID"),
            (json!([{"id":"a"},{"id":"a"}]), "Several items"),
            (
                json!([{"id":"a","type":"file","file":"A.md","x":0,"y":10,"width":30,"height":0}]),
                "positive width and height",
            ),
        ] {
            outside::write(&board.path, json!({"nodes":nodes}).to_string()).unwrap();
            let problem = Board::open(root.path(), "Bridge").err().unwrap_or_default();
            assert!(
                problem.contains("Bridge.canvas") && problem.contains(fault),
                "Bridge.canvas should report {fault}, got {problem}"
            );
        }

        for kind in ["text", "link", "group"] {
            let data = json!({
                "nodes":[
                    {"type":"file","id":"a","file":"A.md","x":0,"y":0,"width":90,"height":60,
                        "color":4,"subpath":false,"splatNoteId":"mistyped"},
                    {"type":"group","id":"b","x":0,"y":0,"width":90,"height":60,
                        "color":{},"label":8,"background":true},
                    {"type":kind,"id":"zero","x":1,"y":2,"width":0,"height":60}
                ],
                "edges":[{"id":"ab","fromNode":"a","toNode":"b","label":1}]
            });
            outside::write(&board.path, data.to_string()).unwrap();
            let read = Board::open(root.path(), "Bridge");
            assert!(
                read.is_ok_and(|board| board
                    .card("a")
                    .is_some_and(|a| a.note() && a.note_id.is_none())
                    && board.card("b").is_some_and(|b| matches!(&b.content,
                        Content::Group { label, background: None } if label.is_empty()))
                    && board.edge("ab").is_some_and(|edge| edge.label.is_empty())
                    && board.warning().is_some()),
                "bad metadata and a zero-sized {kind} leave the board usable"
            );
        }

        let entry = crate::world::note_entry("Places/Élan.md", "Élan", String::new());
        let id = entry.id;
        let target = crate::world::files::Target::for_links(&entry);
        let check = |text: &str| {
            outside::write(&board.path, text).unwrap();
            let boards = stamps(root.path()).unwrap();
            check_removal(root.path(), &target, &boards, None)
        };
        let by_id = format!(r#"{{"nodes":[{{"splatNoteId":"{id}"}}"#);
        for (kind, text) in [
            (
                "escaped path",
                r#"{"nodes":[{"file":"Places\/\u00c9lan.md"}"#,
            ),
            ("note ID", by_id.as_str()),
            ("unfinished string", r#"{"nodes":[{"file":"Places\/\u00"#),
            ("unquoted path", r#"{"nodes":[{"file":Places/Élan.md}"#),
        ] {
            assert!(
                check(text).is_err_and(|why| why.contains("Bridge.canvas")),
                "{kind} on an unreadable board must keep the note"
            );
        }
        assert!(
            matches!(
                check(r#"{"nodes":[{"file":"Places\/\u00c9tang.md"}"#),
                Ok(None)
            ),
            "an unrelated broken board must allow removal"
        );
        outside::write(&board.path, &by_id).unwrap();
        assert!(
            check_retired_id(root.path(), id).is_err_and(|why| why.contains("Bridge.canvas")),
            "an unreadable card still needs its assigned identity"
        );
        // Restoring a plain file keeps its path and the links that use it.
        outside::write(
            &board.path,
            r#"{"nodes":[{"file":"Places\/\u00c9lan.md","label":""}"#,
        )
        .unwrap();
        assert!(
            check_retired_id(root.path(), id).is_ok(),
            "a path and an empty label do not depend on the assigned identity"
        );
    }
}
