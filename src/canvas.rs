//! A campaign canvas owns placements and hand-drawn arrows. World owns the
//! notes. Only a checked write installs a new layout.
use crate::design::memo::{Revised, Revision};
use serde::Deserialize;
use serde_json::{
    Value, json,
    value::{RawValue, to_raw_value},
};
use splat_campaign::changes::Receipt;
use splat_campaign::file_batch::{Change, FileAct};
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
    #[serde(default)]
    pub color: Option<String>,
    #[serde(skip)]
    pub content: Content,
    #[serde(rename = "splatNoteId")]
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

impl Card {
    /// The six JSON Canvas preset colours and the author’s own RGB values are document data.
    pub fn color(&self) -> Option<crate::design::Color> {
        let hex = match self.color.as_deref()? {
            "1" => "fb464c",
            "2" => "e9973f",
            "3" => "e0de71",
            "4" => "44cf6e",
            "5" => "53dfdd",
            "6" => "a882ff",
            custom => custom.strip_prefix('#').filter(|rgb| rgb.len() == 6)?,
        };
        u32::from_str_radix(hex, 16).ok().map(crate::design::Color)
    }

    pub fn note(&self) -> bool {
        matches!(self.content, Content::Note)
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
    #[serde(default)]
    pub label: String,
}

/// Keep the source of each node, arrow and extension. Serialize only an item that changed.
#[derive(Clone, Default)]
struct Document {
    nodes: Vec<Value>,
    edges: Vec<Value>,
    source: BTreeMap<String, Box<RawValue>>,
}

impl Document {
    fn parse(path: &str, text: &str) -> Result<Self, String> {
        Self::read(text.as_bytes()).map_err(|error| format!("Cannot read {path}. {error}"))
    }

    fn read(bytes: &[u8]) -> serde_json::Result<Self> {
        // Collecting straight into a map would discard all but the last copy of a field.
        struct Fields;
        impl<'de> serde::de::Visitor<'de> for Fields {
            type Value = BTreeMap<String, Box<RawValue>>;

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
        let source = serde::Deserializer::deserialize_map(&mut reader, Fields)?;
        reader.end()?;
        let items = |key: &str| serde_json::from_str(source.get(key).map_or("[]", |raw| raw.get()));
        Ok(Self {
            nodes: items("nodes")?,
            edges: items("edges")?,
            source,
        })
    }

    fn text(&self) -> Result<String, String> {
        self.encode()
            .map(|text| text + "\n")
            .map_err(|error| format!("Cannot save the canvas. {error}"))
    }

    fn encode(&self) -> serde_json::Result<String> {
        let mut fields = self.source.clone();
        for (key, items) in [("nodes", &self.nodes), ("edges", &self.edges)] {
            let array = fields.get(key).map_or("[]", |raw| raw.get());
            let raw: Vec<&RawValue> = serde_json::from_str(array)?;
            let mut originals = HashMap::new();
            for item in raw {
                let value: Value = serde_json::from_str(item.get())?;
                originals.insert(
                    value["id"].as_str().unwrap_or_default().to_owned(),
                    (value, item),
                );
            }
            let mut out = Vec::with_capacity(items.len());
            for value in items {
                let id = value["id"].as_str().unwrap_or_default();
                let item = match originals.get(id) {
                    Some((old, raw)) if old == value => (*raw).to_owned(),
                    Some((old, raw)) => {
                        // A move can change x and y on a node with plug-in data.
                        let mut fields: BTreeMap<String, Box<RawValue>> =
                            serde_json::from_str(raw.get())?;
                        let values = value.as_object().expect("an item has an ID");
                        fields.retain(|name, _| values.contains_key(name));
                        for (name, field) in values {
                            if old.get(name) != Some(field) {
                                fields.insert(name.clone(), to_raw_value(field)?);
                            }
                        }
                        to_raw_value(&fields)?
                    }
                    None => to_raw_value(value)?,
                };
                out.push(item);
            }
            fields.insert(key.into(), to_raw_value(&out)?);
        }
        serde_json::to_string_pretty(&fields)
    }
}

/// A card's act, while its canvas can undo it: its bytes are the whole canvas, twice.
#[derive(Clone)]
pub struct Placement(Weak<FileAct>);

impl Placement {
    pub(crate) fn current(&self) -> Option<Arc<FileAct>> {
        self.0.upgrade().filter(|act| !act.superseded())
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
fn may_reference(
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
        let typed = &node["splatNoteId"];
        let by_id = typed.as_str().and_then(|s| Uuid::parse_str(s).ok()) == Some(id);
        node["type"] == "file"
            && match target {
                Some(t) => node["file"] == t.path && (typed.is_null() || by_id),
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
            |node: &Value| node["type"] == "text" && node["text"].as_str().is_some_and(linked);
        if document.nodes.iter().any(text) {
            return Err(format!("{path} links to this note. Remove the link first."));
        }
        let count = document.nodes.iter().filter(|node| uses(node)).count();
        if count == 0 {
            continue;
        }
        if count == 1
            && let Some(act) = &original
            && let [added] = act.files()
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
            let mut card = match Card::deserialize(node) {
                Ok(card) => card,
                Err(error)
                    if node["type"] == "file" && node["file"].as_str().is_some_and(note_path) =>
                {
                    return Err(format!("Card {}. {error}", node["id"]));
                }
                Err(_) => continue,
            };
            card.content = match words("type") {
                "file" if !node["subpath"].is_null() => {
                    Content::Other(format!("{}{}", card.file, words("subpath")))
                }
                "file" if note_path(&card.file) => Content::Note,
                "file" if crate::world::is_image(&card.file) => Content::Image,
                "file" => Content::Other(card.file.clone()),
                "text" => Content::Text(words("text").to_owned()),
                "link" => Content::Link(words("url").to_owned()),
                "group" => Content::Group {
                    label: words("label").to_owned(),
                    background: node["background"].as_str().map(str::to_owned),
                },
                kind => Content::Other(kind.to_owned()),
            };
            if card.width <= 0 || card.height <= 0 {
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
            let edge =
                Edge::deserialize(raw).map_err(|error| format!("Arrow {}. {error}", raw["id"]))?;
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

/// Positions include the hidden items. A second removal must not renumber the first.
#[derive(Default)]
struct Missing(Vec<(usize, Value)>);

impl Missing {
    /// Rebuild the stacking order, then set aside the items that are still missing.
    fn split(&self, live: &mut Vec<Value>, hide: impl Fn(&Value) -> bool) -> Self {
        let mut kept = std::mem::take(live).into_iter();
        let mut all = Vec::with_capacity(kept.len() + self.0.len());
        for (at, item) in &self.0 {
            all.extend(kept.by_ref().take(at.saturating_sub(all.len())));
            all.push(item.clone());
        }
        all.extend(kept);
        let mut missing = Vec::new();
        for (at, item) in all.into_iter().enumerate() {
            if hide(&item) {
                missing.push((at, item));
            } else {
                live.push(item);
            }
        }
        Self(missing)
    }
}

enum Removals {
    None,
    Pending {
        since: Revision,
        nodes: Missing,
        arrows: Missing,
        original: Option<Arc<[u8]>>,
    },
    ChangedOutside,
}

pub struct Wrote {
    pub act: Arc<FileAct>,
    pub words: String,
    pub undo: String,
}

pub struct Board {
    name: String,
    path: PathBuf,
    bytes: Vec<u8>,
    receipt: Receipt,
    removals: Removals,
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
        if crate::session_notes::file_safe(name) != name || name.chars().any(char::is_control) {
            return Err("Choose a canvas name that can be a file name.".into());
        }
        Ok(name)
    }

    pub fn create(root: &Path, name: &str) -> Result<Self, String> {
        let mut board = Self::empty(root, Self::valid_name(name)?)?;
        board.save(None, Layout::default(), ("Created", "create"), "canvas")?;
        Ok(board)
    }

    fn empty(root: &Path, name: &str) -> Result<Self, String> {
        let path = path(root, name)?;
        Ok(Self {
            name: name.to_owned(),
            receipt: Receipt::watch(&path),
            removals: Removals::None,
            path,
            bytes: Vec::new(),
            layout: Revised::default(),
            wrote: None,
        })
    }

    /// Read the file again. A failed read leaves the last good layout, whose bytes still guard
    /// the next edit. The answer says whether the file changed.
    pub fn refresh(&mut self) -> Result<bool, String> {
        let written = self.receipt.ended();
        self.receipt = Receipt::watch(&self.path);
        let bytes =
            fs::read(&self.path).map_err(|error| FileFault::read(&self.path, &error).message())?;
        if bytes == self.bytes && !bytes.is_empty() {
            return Ok(false);
        }
        self.layout = Revised::new(Layout::read(&self.name, &bytes)?);
        if !written && matches!(self.removals, Removals::Pending { .. }) {
            self.removals = Removals::ChangedOutside;
        }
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
        Some(&self.layout.cards[*self.layout.positions.get(id)?])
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

    pub fn warning(&self) -> Option<String> {
        if matches!(self.removals, Removals::ChangedOutside) {
            return Some(format!(
                "{}.canvas changed outside Splat. You can no longer undo earlier card removals.",
                self.name
            ));
        }
        let file = &self.layout.document;
        (file.nodes.len() != self.cards().len() || file.edges.len() != self.edges().len())
            .then(|| "This canvas has items Splat keeps but cannot show.".to_owned())
    }

    fn record(&mut self, act: FileAct, (did, verb): (&str, &str), object: &str) {
        self.receipt = Receipt::watch(&self.path);
        let more = if (verb, object) == ("add", "card") {
            " Undo keeps the note."
        } else {
            ""
        };
        self.wrote = Some(Wrote {
            act: Arc::new(act),
            words: format!("{did} {object}.{more}"),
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
        let act = FileAct::write(vec![made, self.removal()])?;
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
    ) -> Result<(), String> {
        let act = self.install(before, layout, None)?;
        self.record(act, verb, object);
        Ok(())
    }

    fn install(
        &mut self,
        before: Option<Vec<u8>>,
        layout: Layout,
        original: Option<&[u8]>,
    ) -> Result<FileAct, String> {
        let mut bytes = layout.document.text()?.into_bytes();
        if let Some(original) = original
            && Layout::read(&self.name, original)?
                .document
                .text()?
                .as_bytes()
                == bytes
        {
            bytes = original.to_vec();
        }
        let after = Some(bytes.clone());
        let act = FileAct::write(vec![Change {
            path: self.path.clone(),
            before,
            after,
        }])?;
        self.receipt = Receipt::watch(&self.path);
        self.wrote = None;
        self.layout = Revised::new(layout);
        self.bytes = bytes;
        Ok(act)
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
        self.save(before, Layout::of(document)?, verb, object)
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
        let id = crate::hermetic::new_uuid().simple().to_string();
        let mut node = json!({
            "type": "file", "id": id, "x": x, "y": y, "width": width, "height": height
        });
        check_note(file)?;
        link(&mut node, file, note_id);
        self.change(("Added", "add"), "card", |file| file.nodes.push(node))?;
        Ok(id)
    }

    fn require(&self, id: &str) -> Result<&Card, String> {
        self.card(id)
            .filter(|card| card.note())
            .ok_or_else(|| "Choose a card on this canvas.".into())
    }

    pub fn move_card(&mut self, id: &str, x: i32, y: i32) -> Result<(), String> {
        let card = self.require(id)?;
        if (card.x, card.y) == (x, y) {
            return Ok(());
        }
        self.change(("Moved", "move"), "card", |document| {
            let node = item(&mut document.nodes, id);
            (node["x"], node["y"]) = (x.into(), y.into());
        })
    }

    pub fn reconnect(&mut self, id: &str, file: &str, note_id: Option<Uuid>) -> Result<(), String> {
        self.require(id)?;
        check_note(file)?;
        self.change(("Changed", "change to"), "card", |document| {
            link(item(&mut document.nodes, id), file, note_id);
        })
    }

    pub fn removal_history(&self) -> Option<Revision> {
        match self.removals {
            Removals::Pending { since, .. } => Some(since),
            _ => None,
        }
    }

    pub fn remove_card(&mut self, id: &str) -> Result<usize, String> {
        self.require(id)?;
        let count = self.layout.document.edges.len();
        self.set_removed(id, true)?;
        Ok(count - self.layout.document.edges.len())
    }

    pub fn restore(&mut self, id: &str) -> Result<(), String> {
        self.set_removed(id, false)
    }

    fn set_removed(&mut self, id: &str, remove: bool) -> Result<(), String> {
        let mut document = self.layout.document.clone();
        let empty = Missing::default();
        let (since, nodes, arrows, original) = match &self.removals {
            Removals::Pending {
                since,
                nodes,
                arrows,
                original,
            } => (*since, nodes, arrows, original.clone()),
            _ => {
                let original = (document.text()?.as_bytes() != self.bytes)
                    .then(|| Arc::from(self.bytes.as_slice()));
                (self.revision(), &empty, &empty, original)
            }
        };
        let mut hidden: HashSet<_> = nodes
            .0
            .iter()
            .filter_map(|(_, node)| node["id"].as_str())
            .collect();
        if remove {
            hidden.insert(id);
        } else if !hidden.remove(id) {
            return Err("This card is no longer available to restore.".into());
        }
        let missing = |id: &Value| id.as_str().is_some_and(|id| hidden.contains(id));
        let nodes = nodes.split(&mut document.nodes, |node| missing(&node["id"]));
        let arrows = arrows.split(&mut document.edges, |edge| {
            missing(&edge["fromNode"]) || missing(&edge["toNode"])
        });
        let finished = hidden.is_empty();
        let source = if finished { original.as_deref() } else { None };
        self.install(Some(self.bytes.clone()), Layout::of(document)?, source)?;
        self.removals = if finished {
            Removals::None
        } else {
            Removals::Pending {
                since,
                nodes,
                arrows,
                original,
            }
        };
        Ok(())
    }

    pub fn connect(&mut self, from: &str, to: &str, label: &str) -> Result<(), String> {
        self.require(from)?;
        self.card(to).ok_or("Choose a card on this canvas.")?;
        let id = crate::hermetic::new_uuid().simple().to_string();
        let edge = json!({ "id": id, "fromNode": from, "toNode": to, "label": label });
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
            item(&mut document.edges, id)["label"] = label.into();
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
fn item<'a>(items: &'a mut [Value], id: &str) -> &'a mut Value {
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
                doc.edges[0].as_object_mut().unwrap().remove("label");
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
    }

    #[test]
    fn malformed_items_name_the_canvas_and_the_fault() {
        let root = tempfile::tempdir().unwrap();
        let board = Board::create(root.path(), "Bridge").unwrap();
        for field in ["nodes", "edges"] {
            let text = format!(r#"{{"{field}":[{{"id":"first"}}],"{field}":[]}}"#);
            outside::write(&board.path, &text).unwrap();
            let error = Board::open(root.path(), "Bridge").err().unwrap_or_default();
            assert!(
                error.contains("Bridge.canvas")
                    && error.contains(field)
                    && fs::read_to_string(&board.path).unwrap() == text,
                "duplicate canvas arrays are refused without losing either copy: {error}"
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
