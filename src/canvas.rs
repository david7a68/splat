//! A campaign canvas owns placements and hand-drawn arrows. World owns the
//! notes. Only a checked write installs a new layout, with one Undo per canvas.
use crate::design::memo::{Revised, Revision};
use crate::design::outcome::{Done, KeptLine, PaneFrame, Verb};
use crate::design::results::undo::{self, FileUndo, Undone, Undos};
use crate::design::results::{File, Ticket, result_scope};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use splat_campaign::changes::Receipt;
use splat_campaign::file_batch::{Change, FileAct};
use splat_content::file_fault::FileFault;
use std::collections::{HashMap, HashSet};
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
    pub file: String,
    #[serde(rename = "splatNoteId")]
    pub note_id: Option<Uuid>,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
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

/// Keep stacking order, unfamiliar fields and nodes we cannot display.
/// An edit patches just the fields it owns in the original objects.
#[derive(Clone, Default, Deserialize, Serialize)]
struct Document {
    #[serde(default)]
    nodes: Vec<Value>,
    #[serde(default)]
    edges: Vec<Value>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Document {
    fn parse(path: &str, text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| format!("Cannot read {path}. {error}"))
    }

    fn text(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self)
            .map(|mut text| {
                text.push('\n');
                text
            })
            .map_err(|error| format!("Cannot save the canvas. {error}"))
    }
}

enum CardCheck<'a> {
    Remove(&'a crate::world::creation::Target, Option<Arc<FileAct>>),
    Retire(Uuid),
}

/// Only the original Add owns the layout before a placement. A later edit
/// releases it without keeping a copy of each earlier layout in World.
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
    target: &crate::world::creation::Target,
    boards: &[(String, crate::world::Stamp)],
    original: Option<Arc<FileAct>>,
) -> Result<Option<Change>, String> {
    check_cards(root, CardCheck::Remove(target, original), boards)
}

/// Restoring a plain file retires its typed ID. A path-only card still opens it.
pub(crate) fn check_retired_id(root: &Path, id: Uuid) -> Result<(), String> {
    check_cards(root, CardCheck::Retire(id), &stamps(root)?).map(|_| ())
}

fn check_cards(
    root: &Path,
    check: CardCheck<'_>,
    boards: &[(String, crate::world::Stamp)],
) -> Result<Option<Change>, String> {
    let (id, target, original) = match check {
        CardCheck::Remove(target, original) => (target.id, Some(target), original),
        CardCheck::Retire(id) => (id, None, None),
    };
    // Include file nodes with a subpath, even though the board cannot display them.
    let uses = |node: &Value| {
        if node["type"] != "file" {
            return false;
        }
        let typed = &node["splatNoteId"];
        let by_id = typed.as_str().and_then(|s| Uuid::parse_str(s).ok()) == Some(id);
        match target {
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
        if document
            .nodes
            .iter()
            .any(|node| node["type"] == "text" && node["text"].as_str().is_some_and(linked))
        {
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
    placements: HashMap<String, HashMap<Option<Uuid>, usize>>,
    edges: Vec<Edge>,
    edge_positions: HashMap<String, usize>,
}

impl Layout {
    fn read(name: &str, bytes: &[u8]) -> Result<Self, String> {
        let document = serde_json::from_slice(bytes)
            .map_err(|error| format!("Cannot read {name}.canvas. {error}"))?;
        Self::of(document).map_err(|why| format!("Cannot read {name}.canvas. {why}"))
    }

    fn of(document: Document) -> Result<Self, String> {
        let mut cards = Vec::new();
        let mut positions = HashMap::new();
        let mut placements = HashMap::<_, HashMap<_, _>>::new();
        let mut edges = Vec::new();
        let mut edge_positions = HashMap::new();
        for items in [&document.nodes, &document.edges] {
            let mut ids = HashSet::new();
            for item in items {
                let id = item["id"].as_str().ok_or("An item needs a text ID.")?;
                if !ids.insert(id) {
                    return Err(format!("Several items have the ID “{id}”."));
                }
            }
        }
        for node in &document.nodes {
            if node["type"] == "file"
                && node["subpath"].is_null()
                && node["file"].as_str().is_some_and(note_path)
            {
                let card = Card::deserialize(node)
                    .map_err(|error| format!("Card {}. {error}", node["id"]))?;
                if card.width <= 0 || card.height <= 0 {
                    return Err(format!(
                        "Card “{}” needs a positive width and height.",
                        card.file
                    ));
                }
                positions.insert(card.id.clone(), cards.len());
                placements
                    .entry(card.file.clone())
                    .or_default()
                    .entry(card.note_id)
                    .or_insert(cards.len());
                cards.push(card);
            }
        }
        for raw in &document.edges {
            let edge =
                Edge::deserialize(raw).map_err(|error| format!("Arrow {}. {error}", raw["id"]))?;
            if positions.contains_key(&edge.from) && positions.contains_key(&edge.to) {
                edge_positions.insert(edge.id.clone(), edges.len());
                edges.push(edge);
            }
        }
        Ok(Self {
            document,
            cards,
            positions,
            placements,
            edges,
            edge_positions,
        })
    }
}

/// The result store belongs to exactly one file, even when tabs switch.
#[derive(Clone, PartialEq, Eq)]
struct ThisCanvas;
result_scope!(ThisCanvas, ());

/// The board's last write, with its Undo.
type Saved = FileUndo<Board, ThisCanvas, Did>;

/// What the write did, for its words.
struct Did {
    verb: Verb,
    object: &'static str,
}

impl Did {
    fn added_card(&self) -> bool {
        self.verb == Verb::Add && self.object == "card"
    }
}

pub struct Board {
    name: String,
    path: PathBuf,
    bytes: Vec<u8>,
    receipt: Arc<Receipt>,
    layout: Revised<Layout>,
    saved: Undos<Saved>,
    warning: Option<String>,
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
        board.save(None, Layout::default(), Verb::Create, "canvas")?;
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
            saved: Undos::default(),
            warning: None,
        })
    }

    /// Call on reopening a tab. A failed read leaves the last good layout in
    /// place. Its bytes still guard any subsequent edit.
    pub fn refresh(&mut self) -> Result<bool, String> {
        self.receipt = Receipt::watch(&self.path);
        // An act whose files changed ends; a file that cannot be read keeps it.
        undo::changed(self, Self::saved);
        let bytes =
            fs::read(&self.path).map_err(|error| FileFault::read(&self.path, &error).message())?;
        if bytes == self.bytes && !bytes.is_empty() {
            return Ok(false);
        }
        self.layout = Revised::new(Layout::read(&self.name, &bytes)?);
        self.bytes = bytes;
        self.warning = None;
        Ok(true)
    }

    /// A World rename or its Undo can change this file while the tab stays open.
    /// Check one receipt per frame. Only a completed write causes a disk read.
    pub fn follow_write(&mut self) -> Result<bool, String> {
        if self.receipt.ended() {
            return self.refresh();
        }
        Ok(false)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn placement_undo(&self) -> Option<Placement> {
        let saved = self.saved.get(&ThisCanvas)?.value();
        saved
            .about
            .added_card()
            .then(|| Placement(Arc::downgrade(&saved.act)))
    }

    fn saved(&mut self) -> &mut Undos<Saved> {
        &mut self.saved
    }

    pub fn revision(&self) -> Revision {
        self.layout.revision()
    }

    pub fn cards(&self) -> &[Card] {
        &self.layout.cards
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.layout
            .positions
            .get(id)
            .map(|&i| &self.layout.cards[i])
    }

    pub fn edges(&self) -> &[Edge] {
        &self.layout.edges
    }

    pub fn edge(&self, id: &str) -> Option<&Edge> {
        self.layout
            .edge_positions
            .get(id)
            .map(|&i| &self.layout.edges[i])
    }

    /// A file card with no ID follows its path. A typed card also has to
    /// match the note at that path. Leave existing duplicates in file order.
    pub fn placement(&self, file: &str, note: Uuid) -> Option<&Card> {
        let positions = self.layout.placements.get(file)?;
        let at = positions
            .get(&Some(note))
            .into_iter()
            .chain(positions.get(&None))
            .min()?;
        self.cards().get(*at)
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref().or_else(|| {
            let file = &self.layout.document;
            (file.nodes.len() != self.cards().len() || file.edges.len() != self.edges().len())
                .then_some("This canvas has items Splat keeps but cannot show.")
        })
    }

    pub fn result<'f>(&self, frame: &'f PaneFrame) -> Option<KeptLine<'f, ()>> {
        self.saved.get(&ThisCanvas).map(|shown| {
            shown.outcome(frame, |saved| {
                let did = &saved.about;
                let done = if did.object == "canvas" && did.verb != Verb::Create {
                    Done::named(did.verb, &self.name)
                } else {
                    Done::new(did.verb, did.object)
                }
                .undo(());
                if did.added_card() {
                    done.more(crate::sentence!("Undo keeps the note.")).into()
                } else {
                    done.into()
                }
            })
        })
    }

    /// `Some(true)` when undoing creation removed this file. `None` when nothing changed: the
    /// result's line says why, or the press was stale and reaches no other tab or newer act.
    pub fn undo(&mut self, ticket: &Ticket) -> Result<Option<bool>, String> {
        let Undone::Done(saved, warning) =
            undo::press(self, Self::saved, ticket, &(), |_, _| Ok(()))
        else {
            return Ok(None);
        };
        self.warning = warning;
        // Rename creates the destination before retiring the original. Undo
        // runs in reverse, so there is a copy on disk after either first step.
        let Some((path, bytes)) = saved
            .act
            .files()
            .iter()
            .find_map(|change| change.before.as_ref().map(|bytes| (&change.path, bytes)))
        else {
            return Ok(Some(true));
        };
        if path != &self.path {
            self.path.clone_from(path);
            self.name = self
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        self.receipt = Receipt::watch(&self.path);
        self.layout = Revised::new(Layout::read(&self.name, bytes)?);
        self.bytes.clone_from(bytes);
        Ok(Some(false))
    }

    fn record(&mut self, act: FileAct, verb: Verb, object: &'static str) {
        self.warning = act.warning().map(str::to_owned);
        self.receipt = Receipt::watch(&self.path);
        let did = Did { verb, object };
        self.saved
            .record(FileUndo::new(ThisCanvas, act, File::Canvas, did));
    }

    /// Move the exact bytes, including fields that Splat does not display.
    pub fn rename(&mut self, name: &str) -> Result<(), String> {
        let name = Self::valid_name(name)?;
        if name == self.name {
            return Ok(());
        }
        let to = self.path.with_file_name(format!("{name}.canvas"));
        let act = FileAct::write(vec![
            Change {
                path: to.clone(),
                before: None,
                after: Some(self.bytes.clone()),
            },
            self.removal(),
        ])?;
        self.name = name.to_owned();
        self.path = to;
        self.record(act, Verb::Rename, "canvas");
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
        self.record(act, Verb::Remove, "canvas");
        Ok(())
    }

    fn save(
        &mut self,
        before: Option<Vec<u8>>,
        layout: Layout,
        verb: Verb,
        object: &'static str,
    ) -> Result<(), String> {
        let bytes = layout.document.text()?.into_bytes();
        let act = FileAct::write(vec![Change {
            path: self.path.clone(),
            before,
            after: Some(bytes.clone()),
        }])
        .inspect_err(|_| undo::changed(self, Self::saved))?;
        self.record(act, verb, object);
        self.layout = Revised::new(layout);
        self.bytes = bytes;
        Ok(())
    }

    fn change(
        &mut self,
        document: Document,
        verb: Verb,
        object: &'static str,
    ) -> Result<(), String> {
        self.save(
            Some(self.bytes.clone()),
            Layout::of(document)?,
            verb,
            object,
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
        let mut document = self.layout.document.clone();
        let id = crate::hermetic::new_uuid().simple().to_string();
        let mut node = json!({
            "type": "file", "id": id, "x": x, "y": y, "width": width, "height": height
        });
        link(&mut node, file, note_id)?;
        document.nodes.push(node);
        self.change(document, Verb::Add, "card")?;
        Ok(id)
    }

    fn require(&self, id: &str) -> Result<&Card, String> {
        self.card(id)
            .ok_or_else(|| "Choose a card on this canvas.".into())
    }

    pub fn move_card(&mut self, id: &str, x: i32, y: i32) -> Result<(), String> {
        let card = self.require(id)?;
        if (card.x, card.y) == (x, y) {
            return Ok(());
        }
        let mut document = self.layout.document.clone();
        for node in &mut document.nodes {
            if node["id"] == id {
                node["x"] = x.into();
                node["y"] = y.into();
            }
        }
        self.change(document, Verb::Move, "card")
    }

    pub fn reconnect(&mut self, id: &str, file: &str, note_id: Option<Uuid>) -> Result<(), String> {
        self.require(id)?;
        let mut document = self.layout.document.clone();
        for node in &mut document.nodes {
            if node["id"] == id {
                link(node, file, note_id)?;
            }
        }
        self.change(document, Verb::Change, "card")
    }

    pub fn remove_card(&mut self, id: &str) -> Result<(), String> {
        self.require(id)?;
        let mut document = self.layout.document.clone();
        document.nodes.retain(|node| node["id"] != id);
        document
            .edges
            .retain(|edge| edge["fromNode"] != id && edge["toNode"] != id);
        self.change(document, Verb::Remove, "card")
    }

    pub fn connect(&mut self, from: &str, to: &str, label: &str) -> Result<(), String> {
        self.require(from)?;
        self.require(to)?;
        let mut document = self.layout.document.clone();
        document.edges.push(json!({
            "id": crate::hermetic::new_uuid().simple().to_string(),
            "fromNode": from, "toNode": to, "label": label,
        }));
        self.change(document, Verb::Add, "arrow")
    }

    pub fn label(&mut self, id: &str, from: &str, to: &str, label: &str) -> Result<(), String> {
        let mut document = self.layout.document.clone();
        let edge = document
            .edges
            .iter_mut()
            .find(|e| e["id"] == id && e["fromNode"] == from && e["toNode"] == to)
            .ok_or("The arrow is missing. Copy the label to use it again.")?;
        if edge["label"].as_str().unwrap_or_default() != label {
            edge["label"] = label.into();
            self.change(document, Verb::Change, "arrow label")?;
        }
        Ok(())
    }

    pub fn remove_edge(&mut self, id: &str) -> Result<(), String> {
        if self.edge(id).is_none() {
            return Err("Choose an arrow on this canvas.".into());
        }
        let mut document = self.layout.document.clone();
        document.edges.retain(|edge| edge["id"] != id);
        self.change(document, Verb::Remove, "arrow")
    }
}

fn link(node: &mut Value, file: &str, note_id: Option<Uuid>) -> Result<(), String> {
    if !note_path(file) {
        return Err("Choose a Markdown note in this campaign.".into());
    }
    node["file"] = file.into();
    if let Some(id) = note_id {
        node["splatNoteId"] = id.to_string().into();
    } else if let Some(fields) = node.as_object_mut() {
        fields.retain(|key, _| key != "splatNoteId");
    }
    Ok(())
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
            {"id":"map","type":"text","text":"At high tide","x":0,"y":0,"width":80,"height":64},
            {"id":"a","type":"file","file":"Gone.md","x":-42,"y":24,"width":200,"height":150,
             "color":"4","splatNoteId":"6cebc32d-4aa5-4f31-94f4-e417831f0b7d"},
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
        let after: Value = serde_json::from_slice(&fs::read(&board.path).unwrap()).unwrap();
        assert_eq!(
            after, expected,
            "reconnecting changes only the note reference"
        );

        let ticket = board
            .saved
            .get(&ThisCanvas)
            .unwrap()
            .ticket_for_caller_test();
        let other = Board::create(root.path(), "Vote").unwrap();
        // A write the system refuses: the answer gives that cause and names the file, and the
        // next press works.
        use std::os::unix::fs::PermissionsExt;
        let folder = board.path.parent().unwrap().to_owned();
        let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
        mode(0o555).unwrap();
        assert_eq!(
            board.undo(&ticket),
            Ok(None),
            "a refused Undo changes nothing"
        );
        mode(0o755).unwrap();
        let shown = board.saved.get(&ThisCanvas).unwrap();
        let words = shown.refusal().unwrap().words().to_string();
        assert!(
            words.contains("no permission to") && words.contains("River.canvas"),
            "{words}"
        );
        board.undo(&ticket).unwrap();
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
            let ticket = board
                .saved
                .get(&ThisCanvas)
                .unwrap()
                .ticket_for_caller_test();
            board.label(&edge, &a, &b, "").unwrap();
            assert_eq!(
                fs::read(&board.path).unwrap(),
                before,
                "blank label is unchanged, omitted = {omitted}"
            );
            board.undo(&ticket).unwrap();
            assert_eq!(
                board.card(&a).unwrap().x,
                0,
                "Undo still moves the card, omitted = {omitted}"
            );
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
        let target = crate::world::creation::Target::for_links(&entry);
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
