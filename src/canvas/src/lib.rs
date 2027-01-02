//! A campaign canvas owns placements and hand-drawn arrows. World owns the
//! notes. Only a checked write installs a new layout.
use crate::design::memo::{Revised, Revision};
use serde::Deserialize;
use serde_json::{Value, json};
use splat_campaign::changes::Receipt;
use splat_campaign::file_batch::{
    Change, DeletedNote, FileAct, NoteDeletion, Print, Refusal, held, holds,
};
use splat_content::{content, file_fault::FileFault};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

use splat_content_ui::canvas::{Document, Item, check_changes, optional};
use splat_content_ui::link_rename::LinkEdits;
pub use splat_content_ui::{
    canvas::{Placement, board_changes},
    world::canvas::list,
};
use splat_content_ui::{design, hermetic, note_draft, session_notes, world};
use world::canvas::{path, relative};

/// A JSON Canvas node ID is local to the file. A typed World note can
/// additionally identify itself if another file takes its former path.
#[derive(Clone, Debug, Deserialize, PartialEq)]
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
#[derive(Clone, Debug, Default, PartialEq)]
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

/// The place and the size of an item in the file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Frame {
    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub fn between((x, y): (i32, i32), (right, bottom): (i32, i32)) -> Self {
        Self {
            x,
            y,
            width: right.saturating_sub(x),
            height: bottom.saturating_sub(y),
        }
    }

    /// The smallest frame around all of these.
    pub fn around(frames: impl IntoIterator<Item = Self>) -> Option<Self> {
        frames.into_iter().reduce(|a, b| {
            Self::between(
                (a.x.min(b.x), a.y.min(b.y)),
                (a.right().max(b.right()), a.bottom().max(b.bottom())),
            )
        })
    }

    pub fn meets(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    pub fn holds(self, other: Self) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }
}

impl Card {
    pub fn frame(&self) -> Frame {
        Frame {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    pub fn is_group(&self) -> bool {
        matches!(self.content, Content::Group { .. })
    }

    /// This group has the whole of the other card in its frame. A group moves with such cards.
    pub fn holds(&self, card: &Self) -> bool {
        self.is_group() && self.frame().holds(card.frame())
    }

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

    /// It has words that Splat edits. Each card can be selected, moved, resized and removed.
    pub fn editable(&self) -> bool {
        matches!(self.content, Content::Note | Content::Text(_))
    }

    /// Words in the canvas itself. A note card points to words in a different file.
    fn words(&self) -> Option<&str> {
        match &self.content {
            Content::Text(text) | Content::Link(text) | Content::Group { label: text, .. } => {
                Some(text)
            }
            Content::Note | Content::Image | Content::Other(_) => None,
        }
    }

    pub fn caption(&self) -> &str {
        match &self.content {
            Content::Note | Content::Image => &self.file,
            Content::Group { label, .. } => label,
            Content::Text(text) => text
                .lines()
                .map(|line| line.trim_start_matches('#').trim())
                .find(|line| !line.is_empty())
                .unwrap_or("Text"),
            Content::Link(url) | Content::Other(url) => url,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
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
    to_end: Option<String>,
    #[serde(default, rename = "fromEnd", deserialize_with = "optional")]
    from_end: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub color: Option<String>,
}

/// How many ends of an arrow have a head.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heads {
    One,
    Both,
    No,
}

impl Heads {
    pub fn of(edge: &Edge) -> Self {
        match edge.heads() {
            [true, true] => Self::Both,
            [false, false] => Self::No,
            _ => Self::One,
        }
    }
}

impl Edge {
    pub fn color(&self) -> Option<crate::design::Color> {
        color(self.color.as_deref()?)
    }

    /// Whether the start and the end have an arrowhead. JSON Canvas gives one to the end only,
    /// unless the file says otherwise.
    pub fn heads(&self) -> [bool; 2] {
        [
            self.from_end.as_deref() == Some("arrow"),
            self.to_end.as_deref() != Some("none"),
        ]
    }

    /// Follow the only head. With two heads or none, keep the file's order.
    pub fn direction(&self) -> (&str, &str) {
        match self.heads() {
            [true, false] => (&self.to, &self.from),
            _ => (&self.from, &self.to),
        }
    }

    /// Paste compares the relationship after mapping both cards. Keep file order for
    /// Move start/end, and compare sides, colour and extension fields as written.
    fn relationship(&self, item: &Item, from: &str, to: &str) -> Value {
        let mut key = (**item).clone();
        key.as_object_mut().unwrap().remove("id");
        key["fromNode"] = from.into();
        key["toNode"] = to.into();
        let [start, end] = self.heads();
        key["fromEnd"] = start.into();
        key["toEnd"] = end.into();
        key["label"] = self.label.as_str().into();
        key
    }

    /// The arrow between the names of its two cards.
    pub fn sign(&self) -> &'static str {
        match self.heads() {
            [false, true] => "→",
            [true, false] => "←",
            [true, true] => "↔",
            [false, false] => "–",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, serde::Serialize)]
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
    edge_positions: HashMap<String, usize>,
}

impl Layout {
    /// A dangling arrow has source fields but no edge in the layout.
    fn arrows(&self) -> impl Iterator<Item = (&Item, &Edge)> {
        self.document.edges.iter().filter_map(|item| {
            let at = self.edge_positions.get(item["id"].as_str()?)?;
            Some((item, &self.edges[*at]))
        })
    }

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
            let mut card = match Card::deserialize(&**node) {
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
            let edge = Edge::deserialize(&**raw)
                .map_err(|error| format!("Arrow {}. {error}", raw["id"]))?;
            if [&edge.from, &edge.to]
                .into_iter()
                .all(|id| layout.positions.contains_key(id))
            {
                let at = layout.edges.len();
                layout.edge_positions.insert(edge.id.clone(), at);
                layout.edges.push(edge);
            }
        }
        layout.document = document;
        Ok(layout)
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum NoteKey<'a> {
    Id(Uuid),
    Path(&'a str),
}

impl<'a> NoteKey<'a> {
    fn of(card: &'a Card, verified: &HashMap<&str, Uuid>) -> Self {
        let id = card
            .note_id
            .or_else(|| verified.get(card.file.as_str()).copied());
        id.map_or(Self::Path(&card.file), Self::Id)
    }
}

/// Plan the fit and the arrow destinations from the same read of the notes.
pub struct Paste<'a> {
    clip: &'a Clip,
    pub here: HashMap<String, String>,
    seconds: HashMap<&'a str, &'a str>,
}

impl Paste<'_> {
    pub fn added(&self) -> impl Iterator<Item = &Card> + Clone {
        self.clip.cards().iter().filter(|card| {
            !self.here.contains_key(&card.id) && !self.seconds.contains_key(card.id.as_str())
        })
    }
}

/// Some items of a canvas. The clipboard has their JSON Canvas text.
pub struct Clip(Layout);

impl Clip {
    /// Wait for the destination campaign before deciding which cards share a note.
    pub fn read(words: &str) -> Option<Self> {
        let layout = Layout::read("Clipboard", words.as_bytes()).ok()?;
        let all = layout.cards.len() == layout.document.nodes.len();
        (all && !layout.cards.is_empty()).then_some(Self(layout))
    }

    pub fn text(&self) -> Result<String, String> {
        self.0.document.text()
    }

    pub fn cards(&self) -> &[Card] {
        &self.0.cards
    }
}

/// The places a keyboard step changes. When the card is absent the
/// opposite side of the step supplies its place. Arrows use the live route
/// or, when absent, their endpoints. A card takes its incident arrows with it.
pub enum Affected {
    Card {
        id: String,
        frame: Frame,
        caption: String,
    },
    Arrow {
        id: String,
        from: String,
        to: String,
        sign: &'static str,
    },
}

impl Layout {
    fn affected(&self, before: &Self) -> Vec<Affected> {
        let mut items = Vec::new();
        let changed = self.cards.iter().filter(|card| {
            before
                .positions
                .get(&card.id)
                .is_none_or(|&at| before.cards[at] != **card)
        });
        let removed = before
            .cards
            .iter()
            .filter(|card| !self.positions.contains_key(&card.id));
        for card in changed.chain(removed) {
            items.push(Affected::Card {
                id: card.id.clone(),
                frame: card.frame(),
                caption: design::short_name(card.caption(), "Unnamed group"),
            });
        }
        if items.is_empty() {
            let changed = self.edges.iter().filter(|edge| {
                before
                    .edge_positions
                    .get(&edge.id)
                    .is_none_or(|&at| before.edges[at] != **edge)
            });
            let removed = before
                .edges
                .iter()
                .filter(|edge| !self.edge_positions.contains_key(&edge.id));
            for edge in changed.chain(removed) {
                items.push(Affected::Arrow {
                    id: edge.id.clone(),
                    from: edge.from.clone(),
                    to: edge.to.clone(),
                    sign: edge.sign(),
                });
            }
        }
        items
    }
}

pub struct Wrote {
    pub affected: Vec<Affected>,
    pub act: Arc<FileAct>,
    pub words: String,
    pub undo: String,
    /// All words added or changed by the last successful write of this visit.
    pub text: Option<Arc<str>>,
    /// The links that followed a rename.
    pub links: Option<LinkEdits>,
    /// The canvas that a removal took away.
    pub gone: Option<DeletedNote>,
}

impl Wrote {
    /// Only a conversion writes Markdown. Keep its exact heading and body together.
    pub fn created_note(&self) -> Option<Arc<str>> {
        let note = self
            .act
            .files()
            .iter()
            .find(|file| content::is_note_file(&file.path))?;
        let bytes = note.after.as_deref().expect("the new World note");
        Some(
            std::str::from_utf8(bytes)
                .expect("a note made from text")
                .into(),
        )
    }
}

/// Copy whole values, including their line breaks, with a gap between them.
pub fn redo_text<'a>(words: impl Iterator<Item = &'a str>) -> Option<Arc<str>> {
    let words: Vec<_> = words.filter(|s| !s.is_empty()).collect();
    (!words.is_empty()).then(|| words.join("\n\n").into())
}

/// A visit to one text node. Keep the draft across a restart, but only this
/// campaign visit can undo the writes that have already reached the file.
#[derive(serde::Serialize, Deserialize)]
pub struct TextCard {
    pub board: String,
    pub id: String,
    pub at: Option<(i32, i32)>,
    pub words: String,
    /// The card and the side that an arrow to this new card starts from.
    #[serde(default)]
    pub from: Option<(String, Side)>,
    /// The last card and arrow this draft created, including fields that the
    /// rendering model does not know. Older drafts have no proof of ownership.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written_node: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original_arrow: Option<Value>,
    /// This draft made the card. It stays true after the first save.
    #[serde(default)]
    pub made: bool,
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
            from: None,
            written_node: None,
            original_arrow: None,
            made: true,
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
            from: None,
            written_node: None,
            original_arrow: None,
            made: false,
            base: Print::of(&board.bytes),
            wrote: None,
        })
    }

    /// Take the reviewed board as the new base, keeping what this draft created.
    pub fn on_board(&self, board: &Board) -> Option<Self> {
        let mut fresh = Self::open(board, &self.id)
            .or_else(|| Some(Self::new(board, self.at?, String::new())))?;
        fresh.words.clone_from(&self.words);
        fresh.made = self.made;
        fresh.from.clone_from(&self.from);
        fresh.written_node.clone_from(&self.written_node);
        fresh.original_arrow.clone_from(&self.original_arrow);
        Some(fresh)
    }

    fn node<'a>(&self, board: &'a Board) -> Option<&'a Value> {
        board
            .layout
            .document
            .nodes
            .iter()
            .find(|node| node["id"] == self.id)
            .map(|node| &**node)
    }

    pub fn emptied(&self, board: &Board) -> bool {
        self.made
            && self.words.is_empty()
            && self
                .written_node
                .as_ref()
                .is_some_and(|node| self.node(board) == Some(node))
            && board.layout.document.edges.iter().all(|edge| {
                let touches = edge["fromNode"] == self.id || edge["toNode"] == self.id;
                !touches || self.original_arrow.as_ref() == Some(edge)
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
                check_changes((board.owner, board.root()), first.act.files())?;
                first.act.undo()?;
                self.wrote = None;
                board.refresh()?;
                self.base = Print::of(&board.bytes);
            }
            return Ok(());
        }
        match (board.card(id), self.at) {
            (None, Some((x, y))) => {
                // Without its first card there is no arrow. The words stay.
                let arrow = self.from.as_ref().and_then(|(from, side)| {
                    let to = (x, y, width, height);
                    board.arrow(from, id, "", Some(*side), to).ok()
                });
                let original = arrow.as_deref().cloned();
                let object = match arrow {
                    Some(_) => "text card and arrow",
                    None => "text card",
                };
                board.change(("Added", "add"), object, |doc| {
                    doc.nodes.push(Item::new(json!({
                        "type": "text", "id": id, "text": words, "x": x, "y": y,
                        "width": width, "height": height
                    })));
                    doc.edges.extend(arrow);
                })?;
                self.original_arrow = original;
            }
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
        // A reviewed edit has no placement of its own. Never claim an outside
        // change to the card by accepting the board as a new base.
        if self.at.is_some() {
            self.written_node = self.node(board).cloned();
        }
        // Keep the start of this visit, even after several automatic saves.
        if let Some(first) = &mut self.wrote {
            let before = first.act.files()[0].before.clone();
            first.act = Arc::new(FileAct::completed(vec![Change {
                path: board.path.clone(),
                before,
                after: Some(board.bytes.clone()),
            }]));
            let latest = board.wrote.take().expect("the latest card edit");
            first.text = latest.text;
            first.affected = latest.affected;
        } else {
            self.wrote = board.wrote.take();
        }
        Ok(())
    }
}

/// Only creating a new note at a free path can use the last good index
/// after a failed read of the campaign root.
#[derive(Clone, Copy)]
pub enum FileCard<'a> {
    Path(&'a str),
    CreatedAfterFailedRead(&'a world::MadeNote),
}

impl<'a> FileCard<'a> {
    pub fn file(self) -> &'a str {
        match self {
            Self::Path(file) => file,
            Self::CreatedAfterFailedRead(made) => &made.relative,
        }
    }
}

enum Save<'a> {
    Board,
    /// The exact bytes of another canvas.
    Copy(Vec<u8>),
    Place(FileCard<'a>),
    Convert(Change),
}

pub struct Board {
    owner: Uuid,
    name: String,
    path: PathBuf,
    bytes: Vec<u8>,
    receipt: Receipt,
    layout: Revised<Layout>,
    pub wrote: Option<Wrote>,
}

impl Board {
    pub fn open(place: (Uuid, &Path), name: &str) -> Result<Self, String> {
        let mut board = Self::empty(place, name)?;
        board.refresh()?;
        Ok(board)
    }

    fn valid_name(name: &str) -> Result<&str, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Type a canvas name.".into());
        }
        let mut invalid = String::new();
        for c in name.chars() {
            if crate::session_notes::FORBIDDEN_IN_FILE.contains(c) && !invalid.contains(c) {
                if !invalid.is_empty() {
                    invalid.push_str(", ");
                }
                invalid.push(c);
            }
        }
        if let Some((first, last)) = invalid.rsplit_once(", ") {
            return Err(format!("{first} and {last} cannot be in a name."));
        }
        if !invalid.is_empty() {
            return Err(format!("{invalid} cannot be in a name."));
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

    pub fn create(place: (Uuid, &Path), name: &str) -> Result<Self, String> {
        Self::make(place, name, Layout::default(), Save::Board)
    }

    /// A second file with the exact bytes, including fields that Splat does not display.
    pub fn copy(&self, name: &str) -> Result<Self, String> {
        let bytes = held(&self.path, Some(&self.bytes)).map_err(|why| why.words(&self.path))?;
        let bytes = bytes.expect("the canvas has bytes");
        let layout = Layout::read(&self.name, &bytes)?;
        Self::make((self.owner, self.root()), name, layout, Save::Copy(bytes))
    }

    fn make(
        place: (Uuid, &Path),
        name: &str,
        layout: Layout,
        save: Save<'_>,
    ) -> Result<Self, String> {
        let mut board = Self::empty(place, Self::valid_name(name)?)?;
        let object = format!("canvas “{}”", board.name);
        board
            .save(None, layout, ("Created", "create"), &object, save)
            .map_err(|why| Self::name_error(&board.path, &board.name, why))?;
        Ok(board)
    }

    fn empty((owner, root): (Uuid, &Path), name: &str) -> Result<Self, String> {
        let path = path(root, name)?;
        Ok(Self {
            owner,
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

    /// Show this version of the file, which a write just checked. The board on screen can be older
    /// or newer than it.
    pub fn show_checked(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes != self.bytes {
            self.layout = Revised::new(Layout::read(&self.name, bytes)?);
            self.bytes = bytes.to_vec();
        }
        Ok(())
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
        Some(Placement::new(&self.wrote.as_ref()?.act))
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

    pub fn edge_index(&self, id: &str) -> Option<usize> {
        self.layout.edge_positions.get(id).copied()
    }

    pub fn edge(&self, id: &str) -> Option<&Edge> {
        Some(&self.layout.edges[self.edge_index(id)?])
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

    fn record(
        &mut self,
        act: FileAct,
        (did, verb): (&str, &str),
        object: &str,
        text: Option<Arc<str>>,
    ) {
        self.receipt = Receipt::watch(&self.path);
        self.wrote = Some(Wrote {
            affected: Vec::new(),
            act: Arc::new(act),
            words: format!("{did} {object}."),
            undo: format!("Undo {verb} {object}"),
            text,
            links: None,
            gone: None,
        });
    }

    /// Move the exact bytes, including fields that Splat does not display.
    pub fn rename(&mut self, files: &mut world::files::Files, name: &str) -> Result<(), String> {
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
        let save = || {
            FileAct::write(vec![made, self.removal()])
                .map_err(|why| Self::name_error(&to, name, why))
        };
        let names = [&*relative(&self.name)?, &*relative(name)?];
        let (act, followed, links) = files.move_canvas(names, None, save)?;
        self.name = name.to_owned();
        self.path = to;
        self.record(
            act,
            ("Renamed", "rename"),
            &format!("“{name}”"),
            Some(name.into()),
        );
        let wrote = self.wrote.as_mut().expect("the rename");
        wrote.words.push_str(&followed);
        wrote.links = Some(links);
        Ok(())
    }

    fn removal(&self) -> Change {
        Change {
            path: self.path.clone(),
            before: Some(self.bytes.clone()),
            after: None,
        }
    }

    fn root(&self) -> &Path {
        self.path.ancestors().nth(2).expect("Canvases/name.canvas")
    }

    /// Check before making the separate note and again when writing the board.
    pub fn checked_path(&self, creating_after_failed_read: bool) -> Result<String, String> {
        let file = relative(&self.name)?;
        if creating_after_failed_read {
            world::check_explicit_create((self.owner, self.root()), &file)?;
        } else {
            content::check_campaign_note(self.root(), self.owner, &file)?;
        }
        Ok(file)
    }

    pub fn deletion(&self) -> Result<NoteDeletion, String> {
        check_changes((self.owner, self.root()), &[self.removal()])?;
        holds(&self.path, Some(&self.bytes)).map_err(|why| why.words(&self.path))?;
        Ok(NoteDeletion::new(&self.path, Print::of(&self.bytes)))
    }

    pub fn remove(&mut self, plan: &NoteDeletion) -> Result<(), String> {
        check_changes((self.owner, self.root()), &[self.removal()])?;
        let gone = plan.delete(&self.path, &Print::of(&self.bytes))?;
        self.record(
            gone.act().clone(),
            ("Removed", "remove"),
            &format!("“{}”", self.name),
            None,
        );
        self.wrote.as_mut().expect("the removal").gone = Some(gone);
        Ok(())
    }

    fn save(
        &mut self,
        before: Option<Vec<u8>>,
        layout: Layout,
        verb: (&str, &str),
        object: &str,
        save: Save<'_>,
    ) -> Result<(), String> {
        let bytes = match &save {
            Save::Copy(bytes) => bytes.clone(),
            _ => layout.document.text()?.into_bytes(),
        };
        // A new board is empty or an exact copy. Its source keeps all the words.
        let text = before.as_ref().and_then(|_| self.written_words(&layout));
        let after = Some(bytes.clone());
        let board = Change {
            path: self.path.clone(),
            before,
            after,
        };
        let (file, changes) = match save {
            Save::Convert(note) => {
                let changes = vec![note, board];
                check_changes((self.owner, self.root()), &changes)?;
                (relative(&self.name)?, changes)
            }
            _ => {
                let explicit = matches!(save, Save::Place(FileCard::CreatedAfterFailedRead(_)));
                (self.checked_path(explicit)?, vec![board])
            }
        };
        let act = FileAct::write(changes)?;
        content::campaign_note_written(self.root(), self.owner, &file);
        self.record(act, verb, object, text);
        if !self.bytes.is_empty() {
            self.wrote.as_mut().expect("the write").affected = layout.affected(&self.layout);
        }
        self.layout = Revised::new(layout);
        self.bytes = bytes;
        Ok(())
    }

    /// Keep exactly the words Undo will take away. A paste can add labels
    /// between existing cards without adding a single card.
    fn written_words(&self, next: &Layout) -> Option<Arc<str>> {
        let cards = next.cards.iter().filter_map(|card| {
            let words = card.words()?;
            (self.card(&card.id).and_then(Card::words) != Some(words)).then_some(words)
        });
        let labels = next.edges.iter().filter_map(|edge| {
            let old = self.edge(&edge.id);
            old.is_none_or(|old| old.label != edge.label)
                .then_some(edge.label.as_str())
        });
        redo_text(cards.chain(labels))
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
        self.save(before, Layout::of(document)?, verb, object, Save::Board)
    }

    /// The note and its card share one checked write and one canvas Undo.
    pub fn make_note(
        &mut self,
        files: &mut world::files::Files,
        id: &str,
        name: &str,
    ) -> Result<(), String> {
        files.make_from_card(name, |note| {
            let card = self.card(id).ok_or("The text card is gone.")?;
            let Content::Text(words) = &card.content else {
                return Err("The card no longer holds text.".into());
            };
            let (relative, change) = note.with_text(words, card.note_name());
            self.convert(id, relative, change)
        })
    }

    fn convert(&mut self, id: &str, file: &str, note: Change) -> Result<(), String> {
        let mut document = self.layout.document.clone();
        item(&mut document.nodes, id).edit(|node| {
            node["type"] = "file".into();
            node.as_object_mut().unwrap().remove("text");
            link(node, file, None);
        });
        let layout = Layout::of(document)?;
        self.save(
            Some(self.bytes.clone()),
            layout,
            ("Created", "create"),
            crate::world::files::path_and_stem(file).1,
            Save::Convert(note),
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
        self.place(FileCard::Path(file), note_id, (x, y), (width, height), None)
    }

    pub fn place(
        &mut self,
        card: FileCard<'_>,
        note_id: Option<Uuid>,
        (x, y): (i32, i32),
        (width, height): (i32, i32),
        from: Option<(&str, Side)>,
    ) -> Result<String, String> {
        let id = crate::hermetic::new_uuid().simple().to_string();
        let mut node = json!({
            "type": "file", "id": id, "x": x, "y": y, "width": width, "height": height
        });
        let file = card.file();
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
        let mut document = self.layout.document.clone();
        document.nodes.push(Item::new(node));
        document.edges.extend(edge);
        self.save(
            Some(self.bytes.clone()),
            Layout::of(document)?,
            ("Added", "add"),
            object,
            Save::Place(card),
        )?;
        if from.is_some()
            && let Some(wrote) = &mut self.wrote
        {
            wrote.words = format!("Added card and arrow. Undo keeps {file}.");
        }
        Ok(id)
    }

    fn require(&self, id: &str) -> Result<&Card, String> {
        self.card(id)
            .filter(|card| !card.is_group())
            .ok_or_else(|| "Choose a card on this canvas.".into())
    }

    pub fn set_color(&mut self, ids: &HashSet<String>, code: Option<&str>) -> Result<(), String> {
        let mut changed = false;
        let mut group = false;
        for id in ids {
            let card = self.card(id).ok_or("Choose a card on this canvas.")?;
            changed |= card.color.as_deref() != code;
            group |= card.is_group();
        }
        if !changed {
            return Ok(());
        }
        let object = match ids.len() {
            _ if group => "group colour".to_owned(),
            1 => "card colour".to_owned(),
            n => format!("colour of {n} cards"),
        };
        self.change(("Changed", "change"), &object, |file| {
            for node in &mut file.nodes {
                if node["id"].as_str().is_some_and(|id| ids.contains(id)) {
                    node.edit(|node| put(node, "color", code));
                }
            }
        })
    }

    pub fn resize(&mut self, frames: &BTreeMap<String, Frame>) -> Result<(), String> {
        let mut changed = false;
        let mut group = false;
        for (id, frame) in frames {
            let card = self.card(id).ok_or("Choose a card on this canvas.")?;
            changed |= card.frame() != *frame;
            group |= card.is_group();
        }
        if !changed {
            return Ok(());
        }
        let object = match frames.len() {
            _ if group => "group".to_owned(),
            1 => "card".to_owned(),
            n => format!("{n} cards"),
        };
        self.change(("Resized", "resize"), &object, |file| {
            for node in &mut file.nodes {
                if let Some(frame) = node["id"].as_str().and_then(|id| frames.get(id)) {
                    node.edit(|node| {
                        (node["x"], node["y"]) = (frame.x.into(), frame.y.into());
                        node["width"] = frame.width.into();
                        node["height"] = frame.height.into();
                    });
                }
            }
        })
    }

    /// The items with these IDs, and the arrows between them.
    pub fn clip(&self, ids: &HashSet<String>) -> Clip {
        let taken = |id: &Value| id.as_str().is_some_and(|id| ids.contains(id));
        let mut document = Document::default();
        let nodes = self.layout.document.nodes.iter();
        document.nodes = nodes.filter(|node| taken(&node["id"])).cloned().collect();
        let edges = self.layout.document.edges.iter();
        let edges = edges.filter(|edge| taken(&edge["fromNode"]) && taken(&edge["toNode"]));
        document.edges = edges.cloned().collect();
        Clip(Layout::of(document).expect("items of a canvas"))
    }

    /// The cards of the clip whose note has a card on this canvas, each with the ID of that card.
    pub fn already_here(&self, clip: &Clip) -> HashMap<String, String> {
        self.plan_paste(clip).here
    }

    /// Only a path shared by typed and untyped cards needs a read. A missing,
    /// unreadable or reused file leaves the stale card separate for Reconnect.
    fn verified_ids<'a>(&self, clip: &'a Clip) -> HashMap<&'a str, Uuid> {
        let mut verified = HashMap::new();
        for (file, incoming) in &clip.0.placements {
            let here = self.layout.placements.get(file).into_iter().flatten();
            let ids = incoming
                .iter()
                .map(|&i| clip.cards()[i].note_id)
                .chain(here.map(|&i| self.cards()[i].note_id));
            if ids.clone().any(|id| id.is_none())
                && ids.clone().any(|id| id.is_some())
                && content::check_campaign_note(self.root(), self.owner, file).is_ok()
                && let Ok(text) = world::file_fault::read_note(self.root(), file)
                && let Some(id) = content::file_id(&text).whole()
                && ids.flatten().any(|candidate| candidate == id)
            {
                verified.insert(file.as_str(), id);
            }
        }
        verified
    }

    pub fn plan_paste<'a>(&self, clip: &'a Clip) -> Paste<'a> {
        let verified = self.verified_ids(clip);
        let mut placed = HashMap::new();
        // Prefer an explicit ID when an imported canvas already has both cards.
        let notes = self.cards().iter().filter(|card| card.note());
        for card in notes
            .clone()
            .filter(|c| c.note_id.is_some())
            .chain(notes.filter(|c| c.note_id.is_none()))
        {
            placed
                .entry(NoteKey::of(card, &verified))
                .or_insert(&card.id);
        }
        let mut first = HashMap::new();
        let mut paste = Paste {
            clip,
            here: HashMap::new(),
            seconds: HashMap::new(),
        };
        for card in clip.cards().iter().filter(|card| card.note()) {
            let key = NoteKey::of(card, &verified);
            if let Some(&other) = first.get(&key) {
                paste.seconds.insert(&card.id, other);
            } else {
                first.insert(key, card.id.as_str());
                if let Some(&other) = placed.get(&key) {
                    paste.here.insert(card.id.clone(), other.clone());
                }
            }
        }
        paste
    }

    /// Add the items of the clip with new IDs and with every field, also those that Splat does not
    /// read. A note has one card on each canvas: the arrows of the clip go to the card that is here.
    /// Between two cards that were here, only an arrow that is missing comes. Answers the new ID of
    /// each added card or group.
    pub fn paste(
        &mut self,
        clip: &Clip,
        (dx, dy): (i32, i32),
        verb: (&str, &str),
    ) -> Result<HashMap<String, String>, String> {
        self.paste_planned(&self.plan_paste(clip), (dx, dy), verb)
    }

    pub fn paste_planned(
        &mut self,
        paste: &Paste<'_>,
        (dx, dy): (i32, i32),
        verb: (&str, &str),
    ) -> Result<HashMap<String, String>, String> {
        let new_id = || crate::hermetic::new_uuid().simple().to_string();
        let clip = paste.clip;
        let added: Vec<_> = paste.added().collect();
        let copies: HashMap<_, _> = added.iter().map(|c| (c.id.clone(), new_id())).collect();
        let nodes = clip.0.document.nodes.iter().filter_map(|node| {
            let id = node["id"].as_str()?;
            let (copy, card) = (copies.get(id)?, &clip.0.cards[clip.0.positions[id]]);
            let mut node = node.clone();
            node.edit(|node| {
                node["id"] = json!(copy);
                node["x"] = card.x.saturating_add(dx).into();
                node["y"] = card.y.saturating_add(dy).into();
            });
            Some(node)
        });
        // Each arrow already on the board accounts for at most one in the clip.
        let mut known = HashMap::new();
        if !paste.here.is_empty() {
            for (item, edge) in self.layout.arrows() {
                let key = edge.relationship(item, &edge.from, &edge.to);
                *known.entry(key).or_insert(0usize) += 1;
            }
        }
        let end = |id: &str| {
            let id = paste.seconds.get(id).copied().unwrap_or(id);
            copies.get(id).or_else(|| paste.here.get(id))
        };
        let edges = clip.0.arrows().filter_map(|(item, edge)| {
            let (from, to) = (end(&edge.from)?, end(&edge.to)?);
            if !known.is_empty()
                && let Some(count) = known.get_mut(&edge.relationship(item, from, to))
                && *count > 0
            {
                *count -= 1;
                return None;
            }
            let mut copy = item.clone();
            copy.edit(|edge| {
                edge["id"] = json!(new_id());
                (edge["fromNode"], edge["toNode"]) = (json!(from), json!(to));
            });
            Some(copy)
        });
        let (nodes, edges): (Vec<_>, Vec<_>) = (nodes.collect(), edges.collect());
        let object = match (nodes.len(), edges.len()) {
            (0, 0) => return Ok(copies),
            (0, 1) => "arrow".to_owned(),
            (0, n) => format!("{n} arrows"),
            _ => match added.iter().filter(|card| !card.is_group()).count() {
                0 => "group".to_owned(),
                1 => "card".to_owned(),
                n => format!("{n} cards"),
            },
        };
        self.change(verb, &object, |file| {
            file.nodes.extend(nodes);
            file.edges.extend(edges);
        })?;
        Ok(copies)
    }

    /// Why these cards cannot be duplicated.
    pub fn duplicate_blocked(&self, ids: &HashSet<String>) -> Option<&'static str> {
        let note = |id: &String| self.card(id).is_none_or(Card::note);
        ids.iter()
            .any(note)
            .then_some("A note has one card on each canvas. Duplicate only the other cards.")
    }

    pub fn duplicate(
        &mut self,
        ids: &HashSet<String>,
        by: (i32, i32),
    ) -> Result<HashMap<String, String>, String> {
        if let Some(why) = self.duplicate_blocked(ids) {
            return Err(why.into());
        }
        self.paste(&self.clip(ids), by, ("Duplicated", "duplicate"))
    }

    pub fn move_card(&mut self, id: &str, x: i32, y: i32) -> Result<(), String> {
        self.move_cards(&BTreeMap::from([(id.to_owned(), (x, y))]))
    }

    pub fn move_cards(&mut self, positions: &BTreeMap<String, (i32, i32)>) -> Result<(), String> {
        let mut changed = false;
        let mut group = false;
        for (id, pos) in positions {
            let card = self.card(id).ok_or("Choose a card on this canvas.")?;
            changed |= (card.x, card.y) != *pos;
            group |= card.is_group();
        }
        if !changed {
            return Ok(());
        }
        let object = match positions.len() {
            _ if group => "group".to_owned(),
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

    pub fn remove_cards(&mut self, ids: &HashSet<String>) -> Result<usize, String> {
        if ids.iter().any(|id| self.card(id).is_none()) {
            return Err("Choose a card on this canvas.".into());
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

    /// A frame around these cards and behind them, over each group that has all of them. Answers
    /// its ID.
    pub fn group(&mut self, ids: &HashSet<String>) -> Result<String, String> {
        const EDGE: i32 = 20;
        /// The name stands inside the frame, over the cards, also when the board is small.
        const NAME: i32 = 64;
        let cards: Result<Vec<_>, _> = ids.iter().map(|id| self.require(id)).collect();
        let cards = Frame::around(cards?.into_iter().map(Card::frame));
        let cards = cards.ok_or("Choose the cards of the group.")?;
        let frame = Frame::between(
            (cards.x.saturating_sub(EDGE), cards.y.saturating_sub(NAME)),
            (
                cards.right().saturating_add(EDGE),
                cards.bottom().saturating_add(EDGE),
            ),
        );
        self.add_group(frame, cards)
    }

    /// A group with this frame, over each group that has all of the held part.
    pub fn add_group(&mut self, frame: Frame, held: Frame) -> Result<String, String> {
        let Frame {
            x,
            y,
            width,
            height,
        } = frame;
        let id = crate::hermetic::new_uuid().simple().to_string();
        let node = Item::new(json!({
            "type": "group", "id": id, "label": "", "x": x, "y": y,
            "width": width, "height": height
        }));
        let around = |card: &&Card| card.is_group() && card.frame().holds(held);
        let around = self.cards().iter().rfind(around);
        let around = around.map(|card| card.id.clone());
        self.change(("Added", "add"), "group", |file| {
            let last = file
                .nodes
                .iter()
                .position(|node| around.as_ref().is_some_and(|around| node["id"] == **around));
            file.nodes.insert(last.map_or(0, |last| last + 1), node);
        })?;
        Ok(id)
    }

    pub fn group_name(&self, id: &str) -> Result<&str, String> {
        match self.card(id).map(|card| &card.content) {
            Some(Content::Group { label, .. }) => Ok(label),
            _ => Err("The group is no longer on this canvas.".into()),
        }
    }

    pub fn name_group(&mut self, id: &str, label: &str) -> Result<(), String> {
        if self.group_name(id)? == label {
            return Ok(());
        }
        self.change(("Renamed", "rename"), "group", |file| {
            item(&mut file.nodes, id).edit(|node| node["label"] = label.into());
        })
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

    /// The start and the end change places, each with its card and its side. A mark stays at the
    /// start or at the end, so the arrowhead now points at the other card.
    pub fn reverse_edge(&mut self, id: &str) -> Result<(), String> {
        self.edge(id).ok_or("Choose an arrow on this canvas.")?;
        self.change(("Reversed", "reverse"), "arrow", |document| {
            item(&mut document.edges, id).edit(|edge| {
                let fields = edge.as_object_mut().unwrap();
                for (from, to) in [("fromNode", "toNode"), ("fromSide", "toSide")] {
                    let (start, end) = (fields.remove(from), fields.remove(to));
                    fields.extend(end.map(|value| (from.to_owned(), value)));
                    fields.extend(start.map(|value| (to.to_owned(), value)));
                }
            });
        })
    }

    pub fn set_edge_color(&mut self, id: &str, code: Option<&str>) -> Result<(), String> {
        let edge = self.edge(id).ok_or("Choose an arrow on this canvas.")?;
        if edge.color.as_deref() == code {
            return Ok(());
        }
        self.change(("Changed", "change"), "arrow colour", |document| {
            item(&mut document.edges, id).edit(|edge| put(edge, "color", code));
        })
    }

    /// Only an end whose head comes or goes changes in the file. One head can be at either end.
    pub fn set_heads(&mut self, id: &str, heads: Heads) -> Result<(), String> {
        let edge = self.edge(id).ok_or("Choose an arrow on this canvas.")?;
        if Heads::of(edge) == heads {
            return Ok(());
        }
        let now = edge.heads();
        let next = [heads == Heads::Both, heads != Heads::No];
        self.change(("Changed", "change"), "arrow heads", |document| {
            item(&mut document.edges, id).edit(|edge| {
                if now[0] != next[0] {
                    put(edge, "fromEnd", next[0].then_some("arrow"));
                }
                if now[1] != next[1] {
                    put(edge, "toEnd", (!next[1]).then_some("none"));
                }
            });
        })
    }

    /// Move the start or the end of an arrow to this side of a card. The other end stays.
    pub fn move_end(&mut self, id: &str, start: bool, to: &str, side: Side) -> Result<(), String> {
        let edge = self.edge(id).ok_or("Choose an arrow on this canvas.")?;
        self.card(to).ok_or("Choose a card on this canvas.")?;
        let (now, other, node, field) = match start {
            true => (
                (&edge.from, edge.from_side),
                &edge.to,
                "fromNode",
                "fromSide",
            ),
            false => ((&edge.to, edge.to_side), &edge.from, "toNode", "toSide"),
        };
        if other == to {
            return Err("Choose another card for this arrow.".into());
        }
        if now.0 == to && now.1 == Some(side) {
            return Ok(());
        }
        self.change(("Moved", "move"), "arrow end", |document| {
            item(&mut document.edges, id).edit(|edge| {
                edge[node] = to.into();
                edge[field] = json!(side);
            });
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

/// `None` takes the field away.
fn put(item: &mut Value, field: &str, value: Option<&str>) {
    match value {
        Some(value) => item[field] = value.into(),
        None => {
            item.as_object_mut().unwrap().remove(field);
        }
    }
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
    use splat_content_ui::{lookup::ContentIndex, persistence::Campaign};
    use world::files::Files;

    fn take_folder(root: &Path) -> impl FnOnce() {
        let file = root.join("Canvases/Game.md");
        let words = splat_content_ui::library::note_text("Other", "campaign", Some("other"));
        outside::create(&file, &words).unwrap();
        move || {
            splat_campaign::file_batch::remove_read(&file, words.as_bytes()).unwrap();
        }
    }

    #[test]
    fn canvas_writes_keep_the_source_of_untouched_items() {
        use world::files::{Note, Rename};
        let plugin = r#"{ "depth" : 1.00, "name" : "\u0074ide" }"#;
        let a = r#"{ "id":"a", "type":"file", "file":"Bank.md","x":1,"y":0,"width":90,"height":80,"plugin":PLUGIN }"#.replace("PLUGIN", plugin);
        let b = r#"{ "id":"b", "type":"file", "file":"NPCs\/Hob.md","x":1,"y":0,"width":90,"height":80,"plugin":PLUGIN }"#.replace("PLUGIN", plugin);
        let text =
            r#"{ "id":"t","type":"text","text":"\u0054ide","x":0,"y":1,"width":90,"height":60 }"#;
        let arrow =
            r#"{ "id":"ab","fromNode":"a","toNode":"b","label":"\u0054ide","plugin":PLUGIN }"#
                .replace("PLUGIN", plugin);
        // Splat keeps an arrow that lost a card, and does not show it.
        let cut = r#"{ "id":"cut","fromNode":"gone","toNode":"b" }"#;
        let original =
            format!(r#"{{"nodes":[{a},{b},{text}],"edges":[{cut},{arrow}],"extra":{plugin}}}"#);
        for (act, keep_a, keep_b) in [
            ("move", false, true),
            ("new note", true, true),
            ("new arrow", true, true),
            ("remove", true, true),
            ("remove and rename", false, false),
            ("reconnect", false, true),
            ("rename", true, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = Campaign::local(Uuid::from_u128(77), "Sample", dir.path());
            let hob = world::create_made(&campaign, "Hob", &world::WorldType::NPC, "").unwrap();
            assert_eq!(hob.relative, "NPCs/Hob.md");
            let mut board = Board::create(campaign.place(), "Map").unwrap();
            outside::write(&board.path, &original).unwrap();
            board.refresh().unwrap();
            assert!(board.edge("ab").unwrap().from == "a" && board.edge("cut").is_none());
            let rename = || {
                let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
                let mut files = Files::default();
                files.follow(Some(&campaign), Some(&index), true);
                files.rename = Some(Rename {
                    note: Note::of(&index, hob.id).unwrap(),
                    words: "Rook".into(),
                    unlinked: 0,
                });
                files.submit_rename(true);
                assert_eq!(files.error, None);
            };
            let read = || fs::read_to_string(dir.path().join("Canvases/Map.canvas")).unwrap();
            match act {
                "move" => board.move_card("a", 200, 300).unwrap(),
                "new note" => {
                    board.add("Quay.md", None, 0, 1, 90, 80).unwrap();
                }
                "new arrow" => board.connect("b", "a", "New").unwrap(),
                "reconnect" => board.reconnect("a", "Quay.md", None).unwrap(),
                "rename" => rename(),
                _ => {
                    board.remove_cards(&["a".to_owned()].into()).unwrap();
                    let undo = board.wrote.take().unwrap().act;
                    if act == "remove and rename" {
                        rename();
                        let before = read();
                        assert!(
                            undo.undo().is_err() && read() == before,
                            "a World rename stops file Undo"
                        );
                    } else {
                        undo.undo().unwrap();
                    }
                }
            }
            let saved = read();
            let removed = act == "remove and rename";
            assert!(
                saved.contains(text)
                    && saved.contains(cut)
                    && saved.contains(&arrow) != removed
                    && saved.contains(&a) == keep_a
                    && saved.contains(&b) == keep_b
                    && saved.matches(plugin).count() == if removed { 2 } else { 4 },
                "each untouched item keeps its source after {act}: {saved}"
            );
        }
    }

    #[test]
    fn a_paste_keeps_the_source_and_one_card_for_each_note() {
        let root = tempfile::tempdir().unwrap();
        let place = (Uuid::nil(), root.path());
        let [hob, rook] = [1, 2].map(Uuid::from_u128);
        let note = |id: &str, file: &str, note: Option<Uuid>| {
            let typed = note.map_or(String::new(), |id| format!(r#","splatNoteId":"{id}""#));
            format!(
                r#"{{"id":"{id}","type":"file","file":"{file}","x":0,"y":0,"width":90,"height":80{typed}}}"#
            )
        };
        let edge = |id: &str, from: &str, to: &str| {
            format!(
                r#"{{"id":"{id}","fromNode":"{from}","toNode":"{to}","plugin":{{ "n" : 1.00 }}}}"#
            )
        };
        let open = |name: &str, nodes: &[String], edges: &[String]| {
            let mut board = Board::create(place, name).unwrap();
            let words = format!(
                r#"{{"nodes":[{}],"edges":[{}]}}"#,
                nodes.join(","),
                edges.join(",")
            );
            outside::write(&board.path, &words).unwrap();
            board.refresh().unwrap();
            board
        };
        // The first two arrows point the same way. Only the second has the
        // same saved start and end as the existing arrow.
        let parallel = open(
            "Both banks",
            &[note("a", "Hob.md", None), note("b", "Rook.md", None)],
            &[
                edge("first", "b", "a")
                    .replace("plugin", r#"fromEnd":"arrow","toEnd":"none","plugin"#),
                edge("second", "a", "b"),
                edge("back", "a", "b")
                    .replace("plugin", r#"fromEnd":"arrow","toEnd":"none","plugin"#),
                edge("both", "a", "b").replace("plugin", r#"fromEnd":"arrow","plugin"#),
                edge("neither", "a", "b").replace("plugin", r#"toEnd":"none","plugin"#),
            ],
        );
        let mut across = open(
            "One bank",
            &[note("1", "Hob.md", None), note("2", "Rook.md", None)],
            &[edge("here", "1", "2")],
        );
        let arrows = parallel.clip(&["a", "b"].map(str::to_owned).into());
        let before = across.bytes.clone();
        across.paste(&arrows, (0, 0), ("Pasted", "paste")).unwrap();
        let directions: Vec<_> = across
            .edges()
            .iter()
            .map(|edge| (edge.from.as_str(), edge.sign(), edge.to.as_str()))
            .collect();
        assert_eq!(
            directions,
            [
                ("1", "→", "2"),
                ("2", "←", "1"),
                ("1", "←", "2"),
                ("1", "↔", "2"),
                ("1", "–", "2"),
            ],
            "each parallel arrow has its own heads and direction"
        );
        let act = across.wrote.take().unwrap().act;
        let saved = fs::read(&across.path).unwrap();
        across.paste(&arrows, (0, 0), ("Pasted", "paste")).unwrap();
        assert!(across.wrote.is_none(), "a repeat paste adds no arrows");
        assert_eq!(fs::read(&across.path).unwrap(), saved);
        act.undo().unwrap();
        assert_eq!(fs::read(&across.path).unwrap(), before);
        assert_eq!(fs::read(&parallel.path).unwrap(), parallel.bytes);

        let text = r#"{"id":"t","type":"text","text":"\u0054ide","x":2147483000,"y":5,"width":90,"height":60,"plugin":{ "n" : 1.00 }}"#;
        let from = open(
            "River",
            &[
                note("a", "Hob.md", Some(hob)),
                // Splat renamed the file on the other canvas after this copy.
                note("b", "Old/Rook.md", Some(rook)),
                note("c", "Quay.md", None),
                note("d", "Bank.md", None),
                text.to_owned(),
            ],
            &[
                edge("ab", "a", "b").replace("plugin", r#"label":"Owes","plugin"#),
                edge("at", "a", "t"),
                edge("tc", "t", "c"),
                edge("td", "t", "d"),
            ],
        );
        let mut to = open(
            "Vote",
            &[
                note("1", "Hob.md", None),
                note("2", "Rook.md", Some(rook)),
                note("3", "Quay.md", None),
                // Another note took the path of a card without an ID. The path decides.
                note("4", "Gone.md", Some(hob)),
            ],
            &[],
        );
        let ids: HashSet<_> = from.cards().iter().map(|card| card.id.clone()).collect();
        let clip = Clip::read(&from.clip(&ids).text().unwrap()).unwrap();
        let here: BTreeMap<_, _> = to.already_here(&clip).into_iter().collect();
        let pairs = [("a", "4"), ("b", "2"), ("c", "3")];
        assert_eq!(
            here,
            pairs.map(|(a, b)| (a.to_owned(), b.to_owned())).into()
        );
        let copies = to.paste(&clip, (1000, 1), ("Pasted", "paste")).unwrap();
        assert_eq!(
            to.wrote.take().unwrap().text.as_deref(),
            Some("Tide\n\nOwes"),
            "Undo takes the card and the new label between existing notes"
        );
        let (t, d) = (&copies["t"], &copies["d"]);
        assert_eq!((copies.len(), to.cards().len()), (2, 6));
        assert_eq!(
            to.card(t).unwrap().x,
            i32::MAX,
            "no wrap at the end of the plane"
        );
        let ends: Vec<_> = to.edges().iter().map(|e| (&*e.from, &*e.to)).collect();
        assert_eq!(
            ends,
            [("4", "2"), ("4", &**t), (t, "3"), (t, d)],
            "also the missing arrow between two cards that were here"
        );
        let saved = fs::read_to_string(&to.path).unwrap();
        assert!(saved.contains(r#""\u0054ide""#));
        assert_eq!(saved.matches(r#"{ "n" : 1.00 }"#).count(), 5);
        assert_eq!(to.edges()[0].label, "Owes");
        let before = to.bytes.clone();
        assert!(
            to.paste(
                &from.clip(&["a", "b"].map(str::to_owned).into()),
                (0, 0),
                ("", "")
            )
            .unwrap()
            .is_empty()
        );
        assert_eq!(fs::read(&to.path).unwrap(), before, "nothing to add");
        assert!(to.wrote.is_none(), "the existing label adds no step");
        let mut pair = open(
            "Pair",
            &[
                note("1", "Hob.md", Some(hob)),
                note("2", "Rook.md", Some(rook)),
            ],
            &[],
        );
        let arrows = from.clip(&["a", "b"].map(str::to_owned).into());
        assert!(
            pair.paste(&arrows, (0, 0), ("Pasted", "paste"))
                .unwrap()
                .is_empty()
        );
        assert_eq!(pair.wrote.take().unwrap().text.as_deref(), Some("Owes"));
        let group = json!({"id":"g","type":"group","label":"The bank","x":0,"y":0,"width":480,"height":200});
        let card = json!({"id":"t","type":"text","text":"# Tide\n  At dusk.\n","x":10,"y":50,"width":180,"height":100});
        let url = json!({"id":"u","type":"link","url":"https://example.org","x":210,"y":50,"width":180,"height":100});
        let items = json!({"nodes":[group,card,url],"edges":[{"id":"e","fromNode":"t","toNode":"u","label":"See map"}]});
        let items = Clip::read(&items.to_string()).unwrap();
        let copies = pair.paste(&items, (0, 0), ("Pasted", "paste")).unwrap();
        let all = "# Tide\n  At dusk.\n";
        let expected = format!("The bank\n\n{all}\n\nhttps://example.org\n\nSee map");
        assert_eq!(
            pair.wrote.take().unwrap().text.as_deref(),
            Some(expected.as_str())
        );
        pair.duplicate(&copies.into_values().collect(), (0, 200))
            .unwrap();
        assert_eq!(
            pair.wrote.take().unwrap().text.as_deref(),
            Some(expected.as_str())
        );

        // Same two notes, different card IDs. Explicit default heads match the
        // existing debt once. Parallel and opposite debts are separate arrows.
        let mut debts = json!({
            "nodes": [&*from.layout.document.nodes[0], &*from.layout.document.nodes[1]],
            "edges": []
        });
        let mut debt = (*from.layout.document.edges[0]).clone();
        debt["fromEnd"] = json!("none");
        debt["toEnd"] = json!("arrow");
        let mut arrows = Vec::new();
        for (i, extra) in [
            json!({}),
            json!({}),
            json!({"fromEnd":"arrow", "toEnd":"none"}),
            json!({"fromEnd":"arrow"}),
            json!({"color":"4"}),
            json!({"fromSide":"top"}),
            json!({"plugin":{"n":2}}),
            json!({"fromNode":"b","toNode":"a"}),
        ]
        .into_iter()
        .enumerate()
        {
            let mut arrow = debt.clone();
            arrow["id"] = json!(i.to_string());
            arrow
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            arrows.push(arrow);
        }
        debts["edges"] = json!(arrows);
        let clip = Clip::read(&debts.to_string()).unwrap();
        let paste = |board: &mut Board| board.paste(&clip, (0, 0), ("Pasted", "paste")).unwrap();
        assert!(paste(&mut to).is_empty());
        let saved: Value = serde_json::from_slice(&to.bytes).unwrap();
        let new = &saved["edges"].as_array().unwrap()[4..];
        assert_eq!(new.len(), 7, "one existing arrow can match only once");
        for (saved, mut expected) in new.iter().zip(arrows.into_iter().skip(1)) {
            expected["id"] = saved["id"].clone();
            for end in ["fromNode", "toNode"] {
                let mapped = if expected[end] == "a" { "4" } else { "2" };
                expected[end] = json!(mapped);
            }
            assert_eq!(saved, &expected, "keep the direction and all other fields");
        }
        let pasted = to.bytes.clone();
        to.wrote = None;
        assert!(paste(&mut to).is_empty());
        assert!(to.wrote.is_none(), "an identical paste has no Undo");
        assert_eq!(fs::read(&to.path).unwrap(), pasted);

        // Two cards of one note in the clip, by the file and by the ID.
        let twice = open(
            "Twice",
            &[
                note("a", "Quay.md", None),
                note("b", "Quay.md", None),
                note("c", "Rook.md", Some(rook)),
                note("d", "Old/Rook.md", Some(rook)),
            ],
            &[edge("bd", "b", "d")],
        );
        let ids = twice.cards().iter().map(|card| card.id.clone()).collect();
        let clip = Clip::read(&twice.clip(&ids).text().unwrap()).unwrap();
        let mut empty = open("Empty", &[], &[]);
        let copies = empty.paste(&clip, (0, 0), ("Pasted", "paste")).unwrap();
        assert_eq!((copies.len(), empty.cards().len()), (2, 2));
        let arrow = &empty.edges()[0];
        assert_eq!([&arrow.from, &arrow.to], [&copies["a"], &copies["c"]]);

        // Sync moved Hob and gave his old path to Rook. A missing card
        // keeps its arrows until the DM chooses where to reconnect it.
        let old = "Hob.md";
        let write_id = |id| {
            outside::write(root.path().join(old), format!("---\nsplat_id: {id}\n---\n")).unwrap();
        };
        let typed = note("hob", old, Some(hob));
        let plain = note("path", old, None);
        let clue = edge("clue", "hob", "t");
        let clip = |nodes: &[&str]| {
            let words = format!(
                r#"{{"nodes":[{},{}],"edges":[{}]}}"#,
                nodes.join(","),
                text,
                clue
            );
            Clip::read(&words).unwrap()
        };
        let copied = clip(&[&typed]);
        let imported = clip(&[&plain, &typed]);
        for (name, current) in [("Reused", rook), ("Same", hob)] {
            write_id(current);
            let mut to = open(name, std::slice::from_ref(&plain), &[]);
            let before = to.bytes.clone();
            let copies = to.paste(&copied, (0, 0), ("Pasted", "paste")).unwrap();
            let target = &to.edges()[0].from;
            assert_eq!(to.edges()[0].to, copies["t"]);
            assert_eq!(target == "path", current == hob, "the current note decides");
            if current != hob {
                assert_eq!(to.card(target).unwrap().note_id, Some(hob));
                assert_eq!(to.card("path").unwrap().note_id, None);
            }
            to.wrote.take().unwrap().act.undo().unwrap();
            assert_eq!(fs::read(&to.path).unwrap(), before);
            let mut blank = open(&format!("{name} import"), &[], &[]);
            let copies = blank.paste(&imported, (0, 0), ("Pasted", "paste")).unwrap();
            let first = if current == hob { "path" } else { "hob" };
            assert_eq!(blank.edges()[0].from, copies[first], "inside the clip");
            assert_eq!(blank.cards().len(), if current == hob { 2 } else { 3 });
        }
        for words in [
            "Tide",
            "7",
            "{}",
            r#"{"nodes":[]}"#,
            r#"{"nodes":[{"id":"a"}]}"#,
        ] {
            assert!(Clip::read(words).is_none(), "{words}");
        }
    }

    #[test]
    fn reconnect_keeps_the_other_data_and_undo_restores_exact_bytes() {
        let root = tempfile::tempdir().unwrap();
        let place = (Uuid::nil(), root.path());
        let mut board = Board::create(place, "River").unwrap();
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
        let mut open = Board::open(place, "River").unwrap();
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
        let other = Board::create(place, "Vote").unwrap();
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
        assert_eq!(board.remove_cards(&["map".to_owned()].into()).unwrap(), 1);
        board.wrote.take().unwrap().act.undo().unwrap();
        board.refresh().unwrap();
        assert_eq!(board.card("map").unwrap().x, -6);
        assert_eq!(TextCard::open(&board, "map").unwrap().words, edit.words);
    }

    #[test]
    fn unchanged_canvas_label_keeps_move() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create((Uuid::nil(), root.path()), "Ferry").unwrap();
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
    fn moving_an_arrow_end_keeps_the_rest_of_the_arrow() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create((Uuid::nil(), root.path()), "Ferry").unwrap();
        let card = |id: &str, x: i32| json!({"id": id, "type": "text", "text": id, "x": x, "y": 0, "width": 90, "height": 60});
        let arrow = json!({"id": "ab", "fromNode": "a", "fromSide": "right", "toNode": "b",
            "toEnd": "none", "label": "Six hours", "plugin": [1, 2]});
        let original = json!({"nodes": [card("a", 0), card("b", 200), card("c", 400)],
            "edges": [arrow]});
        outside::write(&board.path, original.to_string()).unwrap();
        board.refresh().unwrap();
        for (start, to, side, node, field) in [
            (false, "c", Side::Top, "toNode", "toSide"),
            (false, "b", Side::Bottom, "toNode", "toSide"),
            (true, "c", Side::Left, "fromNode", "fromSide"),
            (true, "a", Side::Top, "fromNode", "fromSide"),
        ] {
            board.move_end("ab", start, to, side).unwrap();
            let mut expected = original.clone();
            expected["edges"][0][node] = to.into();
            expected["edges"][0][field] = json!(side);
            let saved = fs::read(&board.path).unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), expected);
            let act = board.wrote.take().unwrap().act;
            board.move_end("ab", start, to, side).unwrap();
            assert!(board.wrote.is_none(), "the same place writes nothing");
            let other = if start { "b" } else { "a" };
            assert!(board.move_end("ab", start, other, side).is_err());
            assert_eq!(fs::read(&board.path).unwrap(), saved);
            act.undo().unwrap();
            board.refresh().unwrap();
        }
    }

    #[test]
    fn a_colour_or_a_head_changes_only_its_field() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create((Uuid::nil(), root.path()), "Ferry").unwrap();
        let card =
            r#"{ "id":"ID", "type":"text","text":"\u0054ide","x":0,"y":1,"width":90,"height":60 }"#;
        let [a, b] = ["a", "b"].map(|id| card.replace("ID", id));
        let other = r#"{ "id":"ba","fromNode":"b","toNode":"a", "color" : "2","fromEnd":"arrow" }"#;
        let red = "1";
        type Act<'a> = &'a dyn Fn(&mut Board) -> Result<(), String>;
        let color: [Act; 2] = [&|board| board.set_edge_color("ab", Some("1")), &|board| {
            board.set_edge_color("ab", None)
        }];
        let heads: [Act; 3] = [
            &|board| board.set_heads("ab", Heads::One),
            &|board| board.set_heads("ab", Heads::Both),
            &|board| board.set_heads("ab", Heads::No),
        ];
        // The fields before and after. `None`: nothing to write.
        for (act, before, after) in [
            (color[0], json!({}), Some(json!({"color": red}))),
            (
                color[0],
                json!({"color": "#123456"}),
                Some(json!({"color": red})),
            ),
            (color[0], json!({"color": red}), None),
            (color[1], json!({"color": "#123456"}), Some(json!({}))),
            (color[1], json!({}), None),
            (heads[0], json!({}), None),
            (heads[0], json!({"fromEnd": "arrow", "toEnd": "none"}), None),
            (heads[0], json!({"fromEnd": "arrow"}), Some(json!({}))),
            (heads[0], json!({"toEnd": "none"}), Some(json!({}))),
            (heads[1], json!({}), Some(json!({"fromEnd": "arrow"}))),
            (
                heads[1],
                json!({"fromEnd": "arrow", "toEnd": "none"}),
                Some(json!({"fromEnd": "arrow"})),
            ),
            (
                heads[1],
                json!({"toEnd": "none"}),
                Some(json!({"fromEnd": "arrow"})),
            ),
            (heads[2], json!({}), Some(json!({"toEnd": "none"}))),
            (
                heads[2],
                json!({"fromEnd": "arrow"}),
                Some(json!({"toEnd": "none"})),
            ),
            (
                heads[2],
                json!({"fromEnd": "arrow", "toEnd": "none"}),
                Some(json!({"toEnd": "none"})),
            ),
        ] {
            let arrow = |fields: &Value| {
                let mut arrow = json!({"id": "ab", "fromNode": "a", "toNode": "b",
                    "label": "Six hours", "plugin": [1, 2]});
                let fields = fields.as_object().unwrap().clone();
                arrow.as_object_mut().unwrap().extend(fields);
                arrow
            };
            let original = format!(
                r#"{{"nodes":[{a}, {b}],"edges":[{other}, {}],"extra":{{ "n" : 1.00 }}}}"#,
                arrow(&before)
            );
            outside::write(&board.path, &original).unwrap();
            board.refresh().unwrap();
            act(&mut board).unwrap();
            let read = |board: &Board| fs::read_to_string(&board.path).unwrap();
            let saved = read(&board);
            let Some(after) = after else {
                assert_eq!(saved, original, "{before}");
                assert!(board.wrote.is_none(), "no Undo step: {before}");
                continue;
            };
            let kept = [&a, &b, other, r#"{ "n" : 1.00 }"#];
            assert!(kept.iter().all(|part| saved.contains(*part)), "{saved}");
            let edges = serde_json::from_str::<Value>(&saved).unwrap()["edges"].clone();
            assert_eq!(edges[1], arrow(&after), "{before}");
            board.wrote.take().unwrap().act.undo().unwrap();
            assert_eq!(read(&board), original);
            // Without a refresh the board does not know the outside words.
            board.refresh().unwrap();
            let outside = original.replace("Six hours", "Seven hours");
            outside::write(&board.path, &outside).unwrap();
            assert!(act(&mut board).is_err());
            assert_eq!(read(&board), outside, "the outside change stays");
        }
        assert!(board.set_heads("gone", Heads::One).is_err());
    }

    #[test]
    fn a_stale_canvas_cannot_overwrite_an_outside_edit() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create((Uuid::nil(), root.path()), "Vote").unwrap();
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
            if height == 160 {
                let saved = board.bytes.clone();
                let restore = take_folder(root.path());
                let refused = card.save(&mut board, (276, height));
                assert_eq!(
                    fs::read(&board.path).unwrap(),
                    saved,
                    "the text now belongs to another campaign"
                );
                assert!(refused.is_err_and(|why| why.contains("Canvases/Vote.canvas")));
                assert_eq!(card.words, "New words. New words. ");
                restore();
            }
            card.save(&mut board, (276, height)).unwrap();
            assert_eq!(TextCard::open(&board, &card.id).unwrap().words, card.words);
            assert_eq!(board.card(&card.id).unwrap().height, height);
        }
        let mut draft = serde_json::to_value(&card).unwrap();
        // A draft from before an arrow could start a text card.
        draft.as_object_mut().unwrap().remove("from").unwrap();
        let mut recovered: TextCard = serde_json::from_value(draft).unwrap();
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

        // Only a draft with the original arrow can remove a linked card on review.
        let first = board.add("Bell.md", None, 0, 0, 200, 180).unwrap();
        let mut linked = TextCard::new(&board, (300, 0), "At dawn".into());
        linked.from = Some((first, Side::Right));
        linked.save(&mut board, (276, 100)).unwrap();
        linked.words.clear();
        let mut saved = serde_json::to_value(linked).unwrap();
        let current: TextCard = serde_json::from_value(saved.clone()).unwrap();
        assert!(current.emptied(&board));
        let mut prior = saved.clone();
        prior.as_object_mut().unwrap().remove("written_node");
        let earlier: TextCard = serde_json::from_value(prior).unwrap();
        assert!(
            !earlier.emptied(&board),
            "keep a card without its original shape"
        );
        saved.as_object_mut().unwrap().remove("original_arrow");
        let earlier: TextCard = serde_json::from_value(saved).unwrap();
        assert!(!earlier.emptied(&board), "keep an arrow of unknown origin");

        let mut plain = TextCard::new(&board, (0, 0), "Sunset".into());
        plain.save(&mut board, (276, 100)).unwrap();
        plain.words.push_str(" on the river");
        plain.save(&mut board, (276, 160)).unwrap();
        plain.words.clear();
        assert!(plain.emptied(&board));
        let mut other: Value = serde_json::from_slice(&board.bytes).unwrap();
        let node = other["nodes"].as_array_mut().unwrap().last_mut().unwrap();
        node["custom"] = json!({"notes": "The ford floods at night."});
        outside::write(&board.path, other.to_string()).unwrap();
        board.refresh().unwrap();
        assert!(
            !plain.emptied(&board),
            "keep an outside field on an unlinked card"
        );
    }

    #[test]
    fn clearing_a_new_card_keeps_its_first_save_in_another_campaign() {
        let root = tempfile::tempdir().unwrap();
        let mut board = Board::create((Uuid::nil(), root.path()), "Tides").unwrap();
        let original = board.bytes.clone();
        let mut card = TextCard::new(&board, (0, 0), "At dawn".to_owned());
        card.save(&mut board, (276, 100)).unwrap();
        let saved = board.bytes.clone();
        let restore = take_folder(root.path());
        card.words.clear();
        let refused = card.save(&mut board, (276, 100));
        assert_eq!(
            fs::read(&board.path).unwrap(),
            saved,
            "rollback would erase the other campaign’s card"
        );
        assert!(refused.is_err_and(|why| why.contains("Canvases/Tides.canvas")));
        restore();
        card.save(&mut board, (276, 100)).unwrap();
        assert_eq!(fs::read(&board.path).unwrap(), original);
    }

    #[test]
    fn removal_and_undo_wait_for_the_canvas_folder_to_come_back() {
        use content::work::folders_walked;
        use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};

        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let trashed = data.path().join("Trash/files/Votes.canvas");
        set_test_trash(TestTrash {
            data: Some(data.path().to_owned()),
            top: None,
        });
        let campaign = Campaign::local(Uuid::from_u128(77), "Sample", root.path());
        let mut files = Files::default();
        files.follow(Some(&campaign), None, false);
        let mut board = Board::create(campaign.place(), "Votes").unwrap();
        let mut created = board.wrote.take().unwrap().act;
        campaign.read_folder().unwrap();
        let walks = folders_walked();
        let plan = board.deletion().unwrap();
        let restore = take_folder(root.path());
        let refused = files.swap_canvas(&mut created);
        assert!(
            board.path.exists(),
            "Undo create must keep another campaign’s board"
        );
        assert!(refused.is_err_and(|why| why.contains("Canvases/Votes.canvas")));
        for refused in [board.deletion().map(drop), board.remove(&plan)] {
            assert!(
                board.path.exists(),
                "Remove must keep another campaign’s board"
            );
            assert!(refused.is_err_and(|why| why.contains("Canvases/Votes.canvas")));
        }
        assert!(Board::create(campaign.place(), "Raft").is_err());
        assert!(!root.path().join("Canvases/Raft.canvas").exists());
        restore();
        outside::create(&board.path, "{}").unwrap();
        let refused = [board.deletion().map(drop), board.remove(&plan)];
        assert!(refused.iter().all(Result::is_err));
        assert_eq!(fs::read(&board.path).unwrap(), b"{}", "an outside change");
        outside::create(&board.path, &board.bytes).unwrap();
        board.remove(&plan).unwrap();
        let Wrote { act, gone, .. } = board.wrote.take().unwrap();
        let (mut removed, mut gone) = (act, gone);
        assert_eq!(fs::read(&trashed).unwrap(), board.bytes);
        let restore = take_folder(root.path());
        let refused = files.swap_removed_canvas(&mut removed, &mut gone);
        assert!(
            !board.path.exists(),
            "Undo remove would put the board in another campaign"
        );
        assert!(refused.is_err_and(|why| why.contains("Canvases/Votes.canvas")));
        restore();
        let mut swap = || files.swap_removed_canvas(&mut removed, &mut gone);
        swap().unwrap();
        assert_eq!(fs::read(&board.path).unwrap(), board.bytes);
        assert!(!trashed.exists(), "Undo clears the Trash copy");
        swap().unwrap();
        assert!(!board.path.exists(), "Redo removes the board");
        assert_eq!(fs::read(&trashed).unwrap(), board.bytes);
        swap().unwrap();
        // A disk without Trash asks each time, and Redo cannot ask.
        set_test_trash(TestTrash::default());
        assert!(swap().is_err_and(|why| why.contains("Choose Remove canvas again")));
        assert_eq!(fs::read(&board.path).unwrap(), board.bytes);
        assert_eq!(
            folders_walked(),
            walks,
            "Remove, Undo and Redo must not walk the campaign again"
        );
    }

    #[test]
    fn undo_of_a_new_note_checks_its_board_before_removing_either() {
        let root = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::from_u128(77), "Sample", root.path());
        let fields = format!(
            "splat_id: {}\nsplat_kind: campaign\nsplat_name: Sample\nsplat_namespace: sample\n",
            campaign.id
        );
        let own = splat_content::content::formats::fixture("Campaign.md", &fields, "").unwrap();
        outside::create(root.path().join("Campaign.md"), own).unwrap();
        let made = world::create_made(&campaign, "Hob", &world::WorldType::NPC, "").unwrap();
        let note = root.path().join(&made.relative);
        let mut board = Board::create(campaign.place(), "Ferry").unwrap();
        let before = board.bytes.clone();
        board
            .add(&made.relative, Some(made.id), 0, 0, 240, 280)
            .unwrap();
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let mut files = Files::default();
        files.follow(Some(&campaign), Some(&index), true);
        let card = world::files::SavedCard::Canvas(board.placement_undo().unwrap());
        files.record(&campaign, made, Some(card));
        let id = files.acts.newest_first().next().unwrap().id;
        let undo = |files: &mut Files| design::acts::undo(files, |files| &mut files.acts, id);
        let restore = take_folder(root.path());
        let refused = undo(&mut files);
        assert!(
            note.exists(),
            "Undo must check the board before removing the note"
        );
        assert_eq!(fs::read(&board.path).unwrap(), board.bytes);
        assert!(
            refused
                .as_deref()
                .is_some_and(|why| why.contains("Canvases/Ferry.canvas")),
            "{refused:?}"
        );
        restore();
        assert_eq!(undo(&mut files), None);
        assert!(!note.exists());
        assert_eq!(fs::read(&board.path).unwrap(), before);
    }

    #[test]
    fn malformed_items_name_the_canvas_and_the_fault() {
        let root = tempfile::tempdir().unwrap();
        let place = (Uuid::nil(), root.path());
        let board = Board::create(place, "Bridge").unwrap();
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
            let error = Board::open(place, "Bridge").err().unwrap_or_default();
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
            let problem = Board::open(place, "Bridge").err().unwrap_or_default();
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
            let read = Board::open(place, "Bridge");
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
    }
}
