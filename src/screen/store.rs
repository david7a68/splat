//! The campaign's DM screen as its file holds it now, and the acts that change it.
use super::file::{self, Screen};
use super::{Clash, Grid, Kept, Kind, Place, Tab, Tile, new_id};
use crate::design::memo::{Changed, Revised, Revision};
use crate::design::{Acts, HasUndo, ResultOrder, acts::Redo};
use crate::state_context::StateContext;
use splat_campaign::file_batch::{remove_read, write};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const FILE: &str = "DM screen.json";
const CHECK_EVERY: Duration = Duration::from_secs(1);
const NOT_SAVED: &str = "Could not save DM screen.json.";
const CHANGED: &str = "DM screen.json changed outside Splat. Your last change was not saved.";
const PUT_BACK: &str = "put back";
/// The object of a step that changes every grid.
const ALL: &str = "*";
const BUILT_IN: &str = "built-in";

#[cfg(feature = "test-support")]
pub const ASKS_FOR_ITS_WAKE: &str = file!();

#[derive(Default)]
pub struct Follow(Option<Instant>);

impl Follow {
    pub fn due(&mut self, shown: bool, look: bool, ctx: &StateContext) -> bool {
        let due = look || (shown && self.0.is_none_or(|at| at.elapsed() >= CHECK_EVERY));
        if due {
            self.0 = Some(Instant::now());
        }
        if shown {
            ctx.request_repaint_after(CHECK_EVERY);
        }
        due
    }

    /// No check by the clock until something else asks for one.
    #[cfg(feature = "test-support")]
    pub fn hold(&mut self) {
        self.0 = Some(Instant::now() + Duration::from_secs(3600));
    }

    #[cfg(feature = "test-support")]
    pub fn go_to_its_wake(&mut self) -> bool {
        self.0.take().is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub reason: String,
    pub line: Option<usize>,
}

impl Unreadable {
    pub fn headline(&self) -> String {
        match self.line {
            Some(line) => format!("Splat cannot read line {line} of {FILE}."),
            None => format!("Splat cannot read {FILE}."),
        }
    }

    fn io(error: &std::io::Error) -> Self {
        let reason = match error.kind() {
            std::io::ErrorKind::PermissionDenied => "Splat may not read it.",
            std::io::ErrorKind::IsADirectory => "It is a folder, not a file.",
            _ => "The system could not read it.",
        };
        Self {
            reason: reason.to_owned(),
            line: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    pub grid: String,
    pub tile: String,
}

impl TileKey {
    pub fn with(&self, tab: &str) -> TabKey {
        TabKey {
            tile: self.clone(),
            tab: tab.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabKey {
    pub tile: TileKey,
    pub tab: String,
}

impl TabKey {
    /// The tab's name inside its grid. The length keeps two ids apart.
    pub fn local_name(&self) -> String {
        let tile = &self.tile.tile;
        format!("{}:{tile}-{}", tile.len(), self.tab)
    }

    pub fn element_name(&self) -> String {
        format!("{}-{}", self.tile.grid, self.local_name())
    }
}

pub enum View {
    Fault(Unreadable),
    Grid(ShownGrid),
}

#[derive(Clone)]
pub struct ShownGrid {
    pub campaign: Uuid,
    pub at: usize,
    pub grid: Arc<Grid>,
    pub grids: Vec<(String, String)>,
    pub revision: Revision,
}

impl ShownGrid {
    pub fn label(&self) -> &str {
        &self.grids[self.at].1
    }

    pub fn key(&self, tile: &str) -> TileKey {
        TileKey {
            grid: self.grid.id.clone(),
            tile: tile.to_owned(),
        }
    }

    pub fn tiles(&self) -> Vec<(TileKey, &Tile)> {
        let tiles = self.grid.reading_order().into_iter();
        tiles.map(|tile| (self.key(&tile.id), tile)).collect()
    }

    pub fn first_tab(&self, matches: impl Fn(&Kind) -> bool) -> Option<TabKey> {
        self.grid.reading_order().into_iter().find_map(|tile| {
            let tab = tile.tabs.iter().find(|tab| matches(&tab.kind))?;
            Some(self.key(&tile.id).with(&tab.id))
        })
    }

    pub fn lookup_tab(&self) -> Option<TabKey> {
        self.first_tab(|kind| *kind == Kind::Lookup)
    }
}

/// A new tab on its way into a grid.
pub enum New {
    Tab {
        tile: String,
        tab: Tab,
    },
    /// The tile in `beside` gives it room, and keeps that place.
    Tile {
        tile: Tile,
        beside: Option<(String, Place)>,
    },
}

impl New {
    pub fn tab(tile: &str, kind: Kind) -> Self {
        Self::Tab {
            tile: tile.to_owned(),
            tab: Tab::new(new_id(), kind),
        }
    }

    /// The tile that shows it.
    pub fn tile(&self) -> &str {
        match self {
            Self::Tab { tile, .. } => tile,
            Self::Tile { tile, .. } => &tile.id,
        }
    }
}

impl Screen {
    pub fn grid(&self, id: &str) -> Option<&Arc<Grid>> {
        self.grids.iter().find(|grid| grid.id == id)
    }

    pub fn named_grids(&self) -> impl Iterator<Item = (&Grid, String)> {
        let mut names = std::collections::HashSet::new();
        let number = !self.grids.iter().all(|grid| names.insert(&grid.name));
        self.grids.iter().enumerate().map(move |(at, grid)| {
            let label = match number {
                true => format!("{} · {}", at + 1, grid.name),
                false => grid.name.clone(),
            };
            (&**grid, label)
        })
    }

    fn label(&self, id: &str) -> Result<String, String> {
        let mut names = self.named_grids().filter(|(grid, _)| grid.id == id);
        names.next().map(|(_, name)| name).ok_or_else(gone)
    }

    fn grid_mut(&mut self, id: &str) -> Result<&mut Grid, String> {
        let grid = self.grids.iter_mut().find(|grid| grid.id == id);
        grid.map(Arc::make_mut).ok_or_else(gone)
    }

    fn tile(&self, key: &TileKey) -> Option<&Tile> {
        self.grid(&key.grid)?.tile(&key.tile)
    }

    fn tile_mut(&mut self, key: &TileKey) -> Result<&mut Tile, String> {
        let mut tiles = self.grid_mut(&key.grid)?.tiles.iter_mut();
        tiles.find(|tile| tile.id == key.tile).ok_or_else(gone)
    }

    fn tab_mut(&mut self, key: &TabKey) -> Result<(&mut Tile, usize), String> {
        let tile = self.tile_mut(&key.tile)?;
        let at = tile.tabs.iter().position(|tab| tab.id == key.tab);
        Ok((tile, at.ok_or_else(gone)?))
    }

    fn add(&mut self, grid: &str, new: New) -> Result<(&'static str, String), String> {
        let key = |tile| TileKey {
            grid: grid.to_owned(),
            tile,
        };
        let (tab, object) = match &new {
            New::Tab { tab, .. } => (Some(tab), quoted(tab.kind.title())),
            New::Tile { tile, .. } => (tile.tabs.first(), quoted(tile.title())),
        };
        let pin = tab.is_some_and(|tab| matches!(tab.kind, Kind::Entry(_) | Kind::Section(_)));
        match new {
            New::Tab { tile, tab } => {
                let tile = self.tile_mut(&key(tile))?;
                refuse_same(tile, &tab.kind, None)?;
                tile.tabs.push(tab);
            }
            New::Tile { tile, beside } => {
                if let Some((beside, keep)) = beside {
                    self.tile_mut(&key(beside))?.place = keep;
                }
                self.grid_mut(grid)?.tiles.push(tile);
            }
        }
        Ok((if pin { "pin" } else { "add" }, object))
    }

    fn check(&self, undo: bool) -> Result<(), String> {
        let clashes = |grid: &Arc<Grid>| (0..grid.tiles.len()).find_map(|at| grid.clash(at));
        let Some(clash) = self.grids.iter().find_map(clashes) else {
            return Ok(());
        };
        Err(match (clash, undo) {
            (Clash::SecondLookup, true) => {
                "This grid already has Lookup. Remove that tab and try Undo again."
            }
            (Clash::SecondLookup, false) => "This grid already has Lookup.",
            (_, true) => "Another tile uses this space. Move it and try Undo again.",
            (Clash::UnderLeast, _) => "The tile is too small for its tabs.",
            _ => "Another tile uses this space.",
        }
        .to_owned())
    }

    fn same_as(&self, other: &Self) -> bool {
        let pairs = || self.grids.iter().zip(&other.grids);
        self.grids.len() == other.grids.len()
            && self.extra == other.extra
            && pairs().all(|(grid, other)| grid.same_as(other))
    }
}

fn read_or_built_in(bytes: Option<&[u8]>) -> Result<Screen, Unreadable> {
    bytes.map_or_else(|| Ok(file::built_in()), file::read)
}

fn gone() -> String {
    "It is no longer in DM screen.json.".to_owned()
}

/// What an act makes of the file, before the write, with its verb and its object.
struct Made {
    next: Screen,
    verb: &'static str,
    object: String,
}

/// The words of an act, and what it changed.
struct Told {
    words: String,
    label: String,
    /// The object of the result: one line for each part, which is a grid and a tile that changed,
    /// its name, or all of it.
    object: String,
    grid: String,
    before: Part,
    after: Part,
}

/// The part of the layout that a step changes, as it is on one side of the step.
#[derive(Clone)]
enum Part {
    Name(String),
    /// Of one grid, or of the two that a tile went between.
    Tiles(Vec<(TileKey, Option<(usize, Tile)>)>),
    Grid(Option<Arc<Grid>>),
    /// Every grid in its place, the removed ones too.
    Order(Vec<String>),
    All(Screen, Vec<String>),
}

impl Part {
    fn crosses(&self) -> bool {
        let Self::Tiles(tiles) = self else {
            return false;
        };
        tiles.iter().any(|(key, _)| key.grid != tiles[0].0.grid)
    }

    /// The file still has this part as the step left it.
    fn stands(&self, screen: &Screen, id: &str) -> bool {
        let grid = screen.grid(id);
        match self {
            Self::Name(name) => grid.is_some_and(|grid| grid.name == *name),
            Self::Tiles(tiles) => tiles.iter().all(|(key, was)| {
                let there = screen.grid(&key.grid).is_some();
                there && screen.tile(key) == was.as_ref().map(|(_, tile)| tile)
            }),
            Self::Grid(was) => match (grid, was) {
                (Some(grid), Some(was)) => grid.same_as(was),
                (grid, was) => grid.is_none() && was.is_none(),
            },
            Self::Order(order) => {
                let now = screen.grids.iter().map(|grid| &grid.id);
                let was = order.iter().filter(|id| screen.grid(id).is_some());
                now.filter(|id| order.contains(id)).eq(was)
            }
            Self::All(all, _) => screen.same_as(all),
        }
    }

    /// Make this part of `screen` as it is on this side of the step. `places` has every grid, the
    /// removed ones too.
    fn put(&self, id: &str, places: &[String], screen: &mut Screen) -> Result<(), String> {
        match self {
            Self::Name(name) => screen.grid_mut(id)?.name.clone_from(name),
            Self::Grid(grid) => {
                screen.grids.retain(|grid| grid.id != id);
                if let Some(grid) = grid {
                    let place = |id: &str| places.iter().position(|other| other == id);
                    let before = |other: &Arc<Grid>| place(&other.id) < place(id);
                    let at = screen.grids.partition_point(before);
                    screen.grids.insert(at, Arc::clone(grid));
                }
            }
            Self::Order(order) => {
                let place = |grid: &Arc<Grid>| order.iter().position(|id| *id == grid.id);
                let last = order.len();
                screen.grids.sort_by_key(|grid| place(grid).unwrap_or(last));
            }
            Self::Tiles(tiles) => {
                for (key, _) in tiles {
                    let now = &mut screen.grid_mut(&key.grid)?.tiles;
                    now.retain(|tile| tile.id != key.tile);
                }
                for (key, tile) in tiles {
                    let Some((at, tile)) = tile else { continue };
                    let now = &mut screen.grid_mut(&key.grid)?.tiles;
                    now.insert((*at).min(now.len()), tile.clone());
                }
            }
            Self::All(all, _) => screen.clone_from(all),
        }
        Ok(())
    }
}

/// What a step changed: the part as it is now, and as the next Undo or Redo makes it.
#[derive(Clone)]
struct Sides {
    grid: String,
    now: Part,
    other: Part,
}

impl Sides {
    /// The keys need the whole order or the specific tab, without changing
    /// which results a later action replaces.
    fn key_owner(&self) -> Option<String> {
        if matches!(self.now, Part::Order(_)) {
            return Some(ALL.to_owned());
        }
        let (Part::Tiles(now), Part::Tiles(other)) = (&self.now, &self.other) else {
            return None;
        };
        let ([(key, Some((_, a)))], [(_, Some((_, b)))]) = (now.as_slice(), other.as_slice())
        else {
            return None;
        };
        let (a, b) = if a.tabs.len() >= b.tabs.len() {
            (a, b)
        } else {
            (b, a)
        };
        // Moving tabs changes the strip itself. Only an added, removed or
        // edited tab has a different value under its own ID.
        let (at, tab) = a
            .tabs
            .iter()
            .enumerate()
            .find(|(at, tab)| b.tabs.get(*at) != Some(*tab))?;
        if a.tabs.len() == b.tabs.len() && b.tabs[at].id != tab.id {
            return None;
        }
        Some(format!("{}\t#{}\t{}", key.grid, key.tile, tab.id))
    }

    /// The layout with the other side of this step, or why it cannot go there.
    fn turned(&self, places: &[String], now: &Screen, undo: bool) -> Result<Screen, String> {
        if !self.now.stands(now, &self.grid) {
            return Err("Nothing was put back. A later change replaced this one.".into());
        }
        if matches!(self.other, Part::Grid(None)) && now.grids.len() == 1 {
            return Err("The DM screen needs one grid. Add a grid and try Undo again.".into());
        }
        let mut next = now.clone();
        self.other.put(&self.grid, places, &mut next)?;
        next.check(undo)?;
        Ok(next)
    }
}

/// One act of the DM on the layout. Undo and Redo change its two sides over.
struct Step {
    id: ResultOrder,
    object: String,
    sides: Sides,
    /// The exact keys on either side, including every move in a layout reset.
    moves: Vec<(TileKey, TileKey)>,
    undone: bool,
    /// The tab that an Undo shows again.
    shows: Option<(TileKey, Option<String>)>,
}

/// What moved a tile. A run of arrow keys on the same tiles is one step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum By {
    Pointer,
    Arrow,
}

struct KeyRun {
    step: ResultOrder,
    verb: &'static str,
    object: String,
    /// The layout before the first key.
    start: Screen,
    /// What the visit had made of the layout before the first key.
    left: Option<Screen>,
}

/// An Undo that the layout refused.
struct RefusedUndo {
    step: ResultOrder,
    sides: Sides,
    /// The step that ended the reason. Ctrl+Z then takes this Undo first.
    freed: Option<ResultOrder>,
}

/// The layout when Arrange began, and what the steps of Arrange made of it.
struct Visit {
    start: Screen,
    left: Screen,
    /// Current key to key at the start of Arrange. Removal leaves a draft at its last key.
    back: HashMap<TileKey, TileKey>,
    /// Whether the visit has a step. The first act, Undo or Redo of the step decides it: the visit
    /// has what the DM does on the page to a layout that the visit left.
    steps: HashMap<ResultOrder, bool>,
}

/// The grid and the tiles that Undo or Redo changed.
pub struct Turned {
    pub grid: String,
    pub tiles: Vec<String>,
}

/// The tab to restore and the name of the destination before a pin changes it.
pub struct Selection {
    pub tile: TileKey,
    pub tab: Option<String>,
    pub title: Option<String>,
}

pub struct DmScreen {
    root: Option<PathBuf>,
    read: Result<Screen, Unreadable>,
    temporary: Option<Screen>,
    bytes: Option<Vec<u8>>,
    /// The bytes before the first act, which the last Undo writes back as they were.
    original: Option<Option<Vec<u8>>>,
    /// Every grid since the first act, in the file's order. A removed one keeps its place.
    order: Vec<String>,
    follow: Follow,
    /// The page is on screen.
    here: bool,
    /// The last change that Splat did not make. No step from before it can go back.
    outside: ResultOrder,
    key_run: Option<KeyRun>,
    visit: Option<Visit>,
    refused: Vec<RefusedUndo>,
    revision: Revised<u64>,
    pub acts: Acts<DmScreen>,
    /// The screens of the campaigns that were open before, with their results.
    others: HashMap<PathBuf, DmScreen>,
    pub select: Option<(TileKey, Option<String>, bool)>,
    /// The page goes to this tab. `Show` in the result of a pin asks for it.
    pub show: Option<TabKey>,
    /// Arrange goes to what the last Undo or Redo changed.
    pub turned: Option<Turned>,
    /// The tiles that went to another grid since the page looked, each with its key there.
    pub moved: Vec<(TileKey, TileKey)>,
    /// Moved and removed tiles keep their keys until their history ends.
    owners: HashMap<TileKey, TileKey>,
}

impl Default for DmScreen {
    fn default() -> Self {
        Self {
            root: None,
            read: Ok(file::built_in()),
            temporary: None,
            bytes: None,
            original: None,
            order: Vec::new(),
            follow: Follow::default(),
            here: false,
            outside: ResultOrder::default(),
            key_run: None,
            visit: None,
            refused: Vec::new(),
            revision: Revised::new(0),
            acts: Acts::default(),
            others: HashMap::new(),
            select: None,
            show: None,
            turned: None,
            moved: Vec::new(),
            owners: HashMap::new(),
        }
    }
}

impl DmScreen {
    pub fn follow(&mut self, root: Option<&Path>, shown: bool, look: bool, ctx: &StateContext) {
        if root != self.root.as_deref() {
            let mut old = std::mem::take(self);
            old.acts.clear();
            (old.key_run, old.visit) = (None, None);
            let mut others = std::mem::take(&mut old.others);
            if let Some(root) = old.root.clone() {
                others.insert(root, old);
            }
            *self = root.and_then(|r| others.remove(r)).unwrap_or_default();
            (self.root, self.others) = (root.map(Path::to_path_buf), others);
            self.read_file();
        } else if root.is_some() && self.follow.due(shown, look, ctx) {
            self.read_file();
        }
        self.here = shown;
    }

    /// Take the file as it is now. A change that Splat did not make ends every result. The keys
    /// still find the older steps, and say why they cannot go back.
    fn read_file(&mut self) {
        let Some(path) = self.file() else { return };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                let unreadable = Err(Unreadable::io(&error));
                if self.read != unreadable {
                    self.read = unreadable;
                    self.changed();
                }
                return;
            }
        };
        if self.bytes != bytes {
            self.outside = ResultOrder::issue();
            self.acts.all_changed();
            self.key_run = None;
            self.original = None;
            self.order.clear();
            // Arrange can still reset after an outside save of the same layout.
            // The visit can bring back a tile even after its own Undo ends.
            if self.visit.is_none() {
                self.owners.clear();
            }
            self.refused.clear();
            self.take(bytes);
        } else if self.read.is_err() {
            self.take(bytes);
        }
    }

    fn take(&mut self, bytes: Option<Vec<u8>>) {
        let read = read_or_built_in(bytes.as_deref());
        if read.is_ok() {
            self.temporary = None;
        }
        if self.bytes != bytes || self.read != read {
            self.bytes = bytes;
            self.read = read;
            self.changed();
        }
    }

    fn changed(&mut self) {
        self.revision.revise(|reads| {
            *reads += 1;
            Changed::Yes
        });
    }

    pub fn revision(&self) -> Revision {
        self.revision.revision()
    }

    pub fn use_temporary(&mut self) {
        if self.read.is_err() && self.temporary.is_none() {
            self.temporary = Some(file::built_in());
            self.changed();
        }
    }

    pub fn temporary(&self) -> bool {
        self.temporary.is_some()
    }

    pub fn displayed(&self) -> Result<&Screen, &Unreadable> {
        self.temporary.as_ref().map_or_else(|| self.screen(), Ok)
    }

    pub fn screen(&self) -> Result<&Screen, &Unreadable> {
        self.read.as_ref()
    }

    /// The campaign has its own screen, and not the built-in one.
    pub fn has_file(&self) -> bool {
        self.bytes.is_some()
    }

    pub fn file(&self) -> Option<PathBuf> {
        Some(self.root.as_ref()?.join(FILE))
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    #[cfg(feature = "test-support")]
    pub fn follower_to_its_wake(&mut self) -> bool {
        self.follow.go_to_its_wake()
    }

    pub fn view(&self, campaign: Option<Uuid>, kept: &Kept) -> Option<View> {
        let campaign = campaign?;
        self.root.as_ref()?;
        match self.displayed() {
            Ok(screen) => {
                let shown = self.preview(campaign, kept.shown(campaign, screen));
                shown.map(View::Grid)
            }
            Err(unreadable) => Some(View::Fault(unreadable.clone())),
        }
    }

    pub fn preview(&self, campaign: Uuid, at: usize) -> Option<ShownGrid> {
        let screen = self.displayed().ok()?;
        let labels = screen.named_grids();
        Some(ShownGrid {
            campaign,
            at,
            grid: Arc::clone(screen.grids.get(at)?),
            grids: labels.map(|(grid, name)| (grid.id.clone(), name)).collect(),
            revision: self.revision(),
        })
    }

    pub fn tile(&self, key: &TileKey) -> Option<&Tile> {
        self.displayed().ok()?.tile(key)
    }

    pub fn tab(&self, key: &TabKey) -> Option<&Tab> {
        self.tile(&key.tile)?.tab(&key.tab)
    }

    /// Read the file at the click. Fails when it is not as the DM saw it.
    fn fresh(&mut self) -> Result<(), String> {
        let seen = self.bytes.clone();
        self.read_file();
        match &self.read {
            _ if self.bytes != seen => Err(CHANGED.to_owned()),
            Err(why) => Err(format!("{} {}", why.headline(), why.reason)),
            Ok(_) => Ok(()),
        }
    }

    /// The one write of the file, only over the bytes read last.
    fn save(&mut self, bytes: Option<Vec<u8>>) -> Result<(), String> {
        let path = self.file().ok_or("No campaign is open.")?;
        let written = match (&bytes, &self.bytes) {
            (Some(bytes), was) => write(&path, was.as_deref(), bytes),
            (None, Some(was)) => remove_read(&path, was).map(drop),
            (None, None) => Ok(()),
        };
        let Err(refusal) = written else {
            self.take(bytes);
            return Ok(());
        };
        self.read_file();
        Err(match refusal.changed() {
            true => CHANGED.to_owned(),
            false => format!("{NOT_SAVED} {}", refusal.words(&path)),
        })
    }

    /// `change` answers the act's verb and its object. A change that leaves all as it was is none.
    fn make(
        &self,
        change: impl FnOnce(&mut Screen) -> Result<(&'static str, String), String>,
    ) -> Result<Option<Made>, String> {
        let before = self.read.as_ref().map_err(Unreadable::headline)?;
        let mut next = before.clone();
        let (verb, object) = change(&mut next)?;
        if next == *before {
            return Ok(None);
        }
        next.check(false)?;
        Ok(Some(Made { next, verb, object }))
    }

    /// `order` has the places of the grids before the act.
    fn tell(
        &self,
        from: &Screen,
        order: &[String],
        made: &Made,
        destination: Option<&str>,
    ) -> Told {
        let Made {
            next,
            verb,
            object: what,
        } = made;
        let (verb, all) = (*verb, *verb == PUT_BACK);
        let (grid, before, after, place) = match all {
            true => {
                let before = Part::All(from.clone(), order.to_vec());
                let after = Part::All(next.clone(), self.order.clone());
                (String::new(), before, after, None)
            }
            false => between(from, next, [order, &self.order]),
        };
        // Keep the same address in the receipt and its Undo, including
        // when a split creates a second pin of the same entry.
        let address = place.map_or_else(String::new, |(tile, grid)| {
            let Place { col, row, .. } = tile.place;
            let way = if before.crosses() { "to" } else { "in" };
            format!(" {way} {grid}, column {}, row {}", col + 1, row + 1)
        });
        let object = match &before {
            Part::All(..) => ALL.to_owned(),
            Part::Name(_) => format!("{grid}\tname"),
            Part::Tiles(tiles) => {
                let lines = tiles.iter();
                let lines = lines.map(|(key, _)| format!("{}\t#{}", key.grid, key.tile));
                lines.collect::<Vec<_>>().join("\n")
            }
            Part::Grid(_) | Part::Order(_) => format!("{grid}\t{ALL}"),
        };
        let label = match verb {
            "pin" | "replace" => format!("Undo {verb} {what}{address}"),
            "change" => format!("Undo change to {what}"),
            verb => format!("Undo {verb} {what}"),
        };
        let place = if verb == "pin" {
            let with = destination
                .map(|title| format!(" with {}", quoted(title)))
                .unwrap_or_default();
            format!(" to the DM screen,{with}{address}")
        } else {
            address
        };
        let short = format!("{} {what}.", past(verb));
        // Another grid can show the same tile, and another result can have the same words.
        let twin = |tile: &Tile| what.starts_with(&quoted(tile.title()));
        let twins = next.grids.iter().any(|grid| grid.tiles.iter().any(twin));
        let same = twins || self.acts.newest_first().any(|act| act.words == short);
        let words = if verb == "remove tile" && !same {
            short
        } else {
            format!("{} {what}{place}.", past(verb))
        };
        Told {
            object,
            words,
            label,
            grid,
            before,
            after,
        }
    }

    /// Make a change and keep its result. An Undo shows the tab in `shows` again.
    fn act(
        &mut self,
        shows: Option<Selection>,
        redo: Redo,
        change: impl FnOnce(&mut Screen) -> Result<(&'static str, String), String>,
    ) -> Result<(), String> {
        self.act_by(By::Pointer, shows, Vec::new(), redo, change)
    }

    fn act_by(
        &mut self,
        by: By,
        shows: Option<Selection>,
        moves: Vec<(TileKey, TileKey)>,
        redo: Redo,
        change: impl FnOnce(&mut Screen) -> Result<(&'static str, String), String>,
    ) -> Result<(), String> {
        self.fresh()?;
        let Some(made) = self.make(change)? else {
            return Ok(());
        };
        let before = self.read.clone().map_err(|why| why.headline())?;
        let original = self.bytes.clone();
        self.save(self.bytes_of(&made.next))?;
        self.original.get_or_insert(original);
        for grid in before.grids.iter().chain(&made.next.grids) {
            if !self.order.contains(&grid.id) {
                self.order.push(grid.id.clone());
            }
        }
        let order = self.order.clone();
        self.follow_order(&made.next);
        let title = shows.as_ref().and_then(|shown| shown.title.as_deref());
        let mut told = self.tell(&before, &order, &made, title);
        let mut start = before;
        let mut left = self.visit.as_ref().map(|visit| visit.left.clone());
        let last = self.key_run.take().filter(|last| {
            by == By::Arrow
                && (last.verb, &last.object) == (made.verb, &told.object)
                && last.step == ResultOrder::latest()
        });
        if let Some(last) = last.filter(|last| self.acts.retract(&[last.step])) {
            // What a key of this run made free waits for the end of the run.
            for undo in &mut self.refused {
                undo.freed = undo.freed.filter(|step| *step != last.step);
            }
            start = last.start;
            left = last.left;
            if let Some((visit, left)) = self.visit.as_mut().zip(left.as_ref()) {
                visit.left.clone_from(left);
            }
            if start == made.next {
                self.refused_again(last.step);
                return Ok(());
            }
            told = self.tell(&start, &order, &made, title);
        }
        self.replaced(&told.object);
        let id = ResultOrder::step(HasUndo::Now);
        self.visited(id, &told.grid, &told.before, &told.after, &moves);
        if by == By::Arrow {
            self.key_run = Some(KeyRun {
                step: id,
                verb: made.verb,
                object: told.object.clone(),
                start,
                left,
            });
        }
        let mut step = Step {
            id,
            object: told.object.clone(),
            sides: Sides {
                grid: told.grid,
                now: told.after,
                other: told.before,
            },
            moves,
            undone: false,
            shows: shows.map(|shown| (shown.tile, shown.tab)),
        };
        let owner = step.sides.key_owner();
        self.acts.swap_at(
            id,
            told.object,
            told.words,
            told.label,
            redo,
            move |screen| screen.turn(&mut step),
        );
        if let Some(owner) = owner {
            self.acts.owned_by(owner);
        }
        self.refused_again(id);
        Ok(())
    }

    /// The older results of the same tiles end. Their steps stay for the keys.
    fn replaced(&mut self, object: &str) {
        let stale = self.acts.newest_first();
        let stale = stale.filter(|act| overlap(&act.object, object));
        for object in stale.map(|act| act.object.clone()).collect::<Vec<_>>() {
            self.acts.changed(object);
        }
    }

    /// The DM's own bytes when all is as before the first act.
    fn bytes_of(&self, next: &Screen) -> Option<Vec<u8>> {
        let original = self.original.clone();
        let original = original
            .filter(|bytes| read_or_built_in(bytes.as_deref()).is_ok_and(|was| was.same_as(next)));
        original.unwrap_or_else(|| Some(file::write(next)))
    }

    /// Undo or Redo of one step.
    fn turn(&mut self, step: &mut Step) -> Result<(), String> {
        let ended = |screen: &mut Self| {
            screen.acts.forget_before(screen.outside);
            Err("Nothing was put back. DM screen.json changed since.".to_owned())
        };
        match self.fresh() {
            Err(why) if why != CHANGED => {
                return Err(format!("Splat could not put DM screen.json back. {why}"));
            }
            _ if step.id < self.outside => return ended(self),
            Err(why) => return Err(why),
            Ok(()) => {}
        }
        let sides = &mut step.sides;
        let now = self.read.clone().map_err(|why| why.headline())?;
        let turned = sides.turned(&self.order, &now, !step.undone);
        self.refused.retain(|undo| undo.step != step.id);
        let next = match turned {
            Ok(next) => next,
            Err(why) => {
                if !step.undone {
                    self.refused.push(RefusedUndo {
                        step: step.id,
                        sides: sides.clone(),
                        freed: None,
                    });
                }
                return Err(why);
            }
        };
        let mut turned = Turned {
            grid: sides.grid.clone(),
            tiles: Vec::new(),
        };
        if let Part::Tiles(was) = &sides.other {
            for (key, _) in was.iter().filter(|(_, tile)| tile.is_some()) {
                // A tile that goes back is on the other grid of the step.
                turned.grid.clone_from(&key.grid);
                turned.tiles.push(key.tile.clone());
            }
        }
        let shows = step.shows.as_ref().and_then(|(key, tab)| {
            // Redo shows the tab that it brings.
            let new = |tab: &&Tab| self.tab(&key.with(&tab.id)).is_none();
            let tab = match step.undone {
                true => Some(next.tile(key)?.tabs.iter().find(new)?.id.clone()),
                false => tab.clone(),
            };
            let shown = tab.as_ref().map(|tab| key.with(tab));
            let restored = shown.is_some_and(|key| self.tab(&key).is_none());
            Some((key.clone(), tab, restored))
        });
        match self.save(self.bytes_of(&next)) {
            Err(why) if why == CHANGED => return ended(self),
            Err(why) => {
                return Err(why.replace(NOT_SAVED, "Splat could not put DM screen.json back."));
            }
            Ok(()) => {}
        }
        if let Part::Order(order) | Part::All(_, order) = &sides.other {
            self.order_back(order);
        }
        self.follow_order(&next);
        for (from, to) in &mut step.moves {
            std::mem::swap(from, to);
        }
        self.visited(step.id, &sides.grid, &sides.now, &sides.other, &step.moves);
        self.key_run = None;
        self.select = shows;
        self.turned = Some(turned);
        if step.undone {
            self.replaced(&step.object);
            self.acts.show_result(step.id);
        }
        std::mem::swap(&mut sides.now, &mut sides.other);
        step.undone = !step.undone;
        self.refused_again(step.id);
        Ok(())
    }

    /// The step `by` changed the layout. When it ended the reason of a refused Undo, Ctrl+Z tries
    /// that Undo first. When the reason is there again, the keys pass over that Undo again.
    fn refused_again(&mut self, by: ResultOrder) {
        let Ok(now) = &self.read else { return };
        // The newest step goes last, so Ctrl+Z takes it before the others.
        self.refused.sort_by_key(|undo| undo.step);
        for undo in &mut self.refused {
            match undo.sides.turned(&self.order, now, true) {
                Ok(_) if undo.freed.is_none() => {
                    undo.freed = Some(by);
                    self.acts.try_again(undo.step);
                }
                Ok(_) => {}
                Err(why) => {
                    undo.freed = None;
                    self.acts.refuse_again(undo.step, why);
                }
            }
        }
    }

    /// A step was made, undone or made again. The visit has it when it had the step before, or when
    /// the DM is on the page and meets the step for the first time. It has none that stands on
    /// something from another page or program.
    fn visited(
        &mut self,
        id: ResultOrder,
        grid: &str,
        before: &Part,
        after: &Part,
        moves: &[(TileKey, TileKey)],
    ) {
        // A reset can bring back a removed tile. It can acquire its first draft
        // then, before Undo moves another tile back into the same grid.
        if let Part::Tiles(tiles) = before {
            for (key, tile) in tiles {
                if tile.is_some() && self.tile(key).is_none() {
                    self.owners
                        .entry(key.clone())
                        .or_insert_with(|| key.clone());
                }
            }
        }
        self.moved.extend_from_slice(moves);
        for (from, to) in moves {
            let owner = self
                .owners
                .entry(from.clone())
                .or_insert_with(|| from.clone())
                .clone();
            self.owners.insert(to.clone(), owner);
        }
        let Some(visit) = &mut self.visit else { return };
        let mut left = visit.left.clone();
        let has = visit.steps.entry(id).or_insert(self.here);
        *has =
            *has && before.stands(&left, grid) && after.put(grid, &self.order, &mut left).is_ok();
        if *has {
            visit.left = left;
            for (from, to) in moves {
                let start = visit.back.remove(from).unwrap_or_else(|| from.clone());
                if start != *to {
                    visit.back.insert(to.clone(), start);
                }
            }
        }
    }

    /// Arrange begins or ends.
    pub fn arrange(&mut self, on: bool) {
        self.key_run = None;
        let start = self.read.as_ref().ok().filter(|_| on);
        self.visit = start.map(|start| Visit {
            start: start.clone(),
            left: start.clone(),
            back: HashMap::new(),
            steps: HashMap::new(),
        });
    }

    /// Why the layout from before Arrange cannot come back now.
    pub fn layout_waits(&self) -> Option<&'static str> {
        let Some((visit, now)) = self.visit.as_ref().zip(self.read.as_ref().ok()) else {
            return Some("The DM screen is not in Arrange.");
        };
        if visit.start.same_as(now) {
            return Some("The layout is as it was.");
        }
        (!visit.left.same_as(now))
            .then_some("The layout also changed outside Arrange. Put the tiles back yourself.")
    }

    /// Every grid is again as it was when Arrange began. This is one step too.
    pub fn put_layout_back(&mut self) -> Result<(), String> {
        self.fresh()?;
        if let Some(why) = self.layout_waits() {
            return Err(why.to_owned());
        }
        let visit = self.visit.as_ref().ok_or_else(gone)?;
        let start = visit.start.clone();
        let moves = visit
            .back
            .iter()
            .map(|(from, to)| (from.clone(), to.clone()))
            .collect();
        self.act_by(By::Pointer, None, moves, Redo::NoWords, |screen| {
            *screen = start;
            Ok((PUT_BACK, "the layout".to_owned()))
        })
    }

    /// These grids are again in the order of a step, the removed ones too.
    fn order_back(&mut self, step: &[String]) {
        let places = self.order.iter_mut().filter(|id| step.contains(id));
        places.zip(step).for_each(|(id, was)| id.clone_from(was));
    }

    /// The removed grids keep their places among the others, in the order that the DM made. An Undo
    /// puts them back there.
    fn follow_order(&mut self, now: &Screen) {
        let mut next = now.grids.iter().map(|grid| &grid.id);
        for id in self.order.iter_mut().filter(|id| now.grid(id).is_some()) {
            if let Some(next) = next.next() {
                id.clone_from(next);
            }
        }
    }

    /// The name that a new grid has until the DM gives it another.
    pub fn new_grid_name(&self) -> String {
        let grids = self.screen().map_or(&[][..], |screen| &screen.grids);
        free_name(grids, (grids.len() + 1..).map(|n| format!("Grid {n}")))
    }

    pub fn add_grid(&mut self, name: &str) -> Result<String, String> {
        let (id, name) = (new_id(), named(name)?);
        self.act(None, Redo::copy(name), |screen| {
            screen.grids.push(Arc::new(Grid::new(&id, name)));
            Ok(("add", quoted(name)))
        })?;
        Ok(id)
    }

    /// A second grid with the same tiles, at the end.
    pub fn copy_grid(&mut self, of: &str) -> Result<String, String> {
        let id = new_id();
        self.act(None, Redo::NoWords, |screen| {
            let mut copy = Grid::clone(screen.grid(of).ok_or_else(gone)?);
            let first = format!("{} copy", copy.name);
            let names = (2..).map(|n| format!("{first} {n}"));
            copy.name = free_name(&screen.grids, std::iter::once(first.clone()).chain(names));
            copy.id.clone_from(&id);
            let name = quoted(&copy.name);
            screen.grids.push(Arc::new(copy));
            Ok(("add", name))
        })?;
        Ok(id)
    }

    /// The grid changes places with the one before it, or after it.
    pub fn move_grid(&mut self, id: &str, later: bool) -> Result<(), String> {
        self.act(None, Redo::NoWords, |screen| {
            let name = quoted(screen.label(id)?);
            let at = screen.grids.iter().position(|grid| grid.id == id);
            let at = at.ok_or_else(gone)?;
            let to = if later { at + 1 } else { at.saturating_sub(1) };
            if to < screen.grids.len() {
                screen.grids.swap(at, to);
            }
            Ok(("move", format!("grid {name}")))
        })
    }

    /// The DM takes the built-in screen as it is. It is then a screen like one that they arranged.
    pub fn keep_built_in(&mut self) -> Result<(), String> {
        self.fresh()?;
        if self.has_file() {
            return Ok(());
        }
        let kept = file::write(&file::built_in());
        self.save(Some(kept.clone()))?;
        // An Undo of a later step goes back to these tiles, and keeps the file.
        self.original = None;
        let words = "The DM screen shows its tiles.";
        let (id, label) = (ResultOrder::step(HasUndo::Now), "Undo show the tiles");
        let mut shown = true;
        // No tile changed, so a later change of one leaves this step.
        self.acts
            .swap_at(id, BUILT_IN, words, label, Redo::NoWords, move |screen| {
                screen.fresh()?;
                let (now, next) = match shown {
                    true => (Some(&kept), None),
                    false => (None, Some(kept.clone())),
                };
                if screen.bytes.as_ref() != now {
                    return Err("Nothing was put back. DM screen.json changed since.".to_owned());
                }
                screen.save(next)?;
                screen.original = None;
                shown = !shown;
                Ok(())
            });
        Ok(())
    }

    pub fn rename_grid(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = named(name)?;
        self.act(None, Redo::copy(name), |screen| {
            name.clone_into(&mut screen.grid_mut(id)?.name);
            Ok(("rename", quoted(screen.label(id)?)))
        })
    }

    pub fn remove_grid(&mut self, id: &str) -> Result<(), String> {
        self.act(None, Redo::NoWords, |screen| {
            if screen.grids.len() == 1 {
                return Err("The DM screen needs one grid.".to_owned());
            }
            let object = format!("grid {}", quoted(screen.label(id)?));
            screen.grids.retain(|grid| grid.id != id);
            Ok(("remove", object))
        })
    }

    /// Add a tab or a tile. An Undo shows the tab in `shows` again.
    pub fn add(&mut self, grid: &str, new: New, shows: Option<Selection>) -> Result<(), String> {
        let tabs: &[Tab] = match &new {
            New::Tab { tab, .. } => std::slice::from_ref(tab),
            New::Tile { tile, .. } => &tile.tabs,
        };
        let redo = section_words(tabs.iter().map(|tab| &tab.kind));
        self.act(shows, redo, |screen| screen.add(grid, new))
    }

    /// The grid that `add` makes. Nothing is written.
    pub fn try_add(&self, grid: &str, new: New) -> Option<Arc<Grid>> {
        let made = self.make(|screen| screen.add(grid, new)).ok()??;
        made.next.grid(grid).cloned()
    }

    pub fn remove_tile(&mut self, key: &TileKey) -> Result<(), String> {
        self.act(None, Redo::NoWords, |screen| {
            let tile = screen.tile_mut(key)?;
            let mut object = quoted(tile.title());
            if tile.tabs.len() > 1 {
                object.push_str(&format!(" with {} tabs", tile.tabs.len()));
            }
            let grid = screen.grid_mut(&key.grid)?;
            grid.tiles.retain(|tile| tile.id != key.tile);
            Ok(("remove tile", object))
        })
    }

    pub fn place_tile(&mut self, key: &TileKey, to: Place, by: By) -> Result<(), String> {
        self.act_by(by, None, Vec::new(), Redo::NoWords, |screen| {
            let tile = screen.tile_mut(key)?;
            let resized = tile.place.span != to.span;
            tile.place = to;
            let verb = if resized { "resize" } else { "move" };
            Ok((verb, quoted(tile.title())))
        })
    }

    /// The new places of the tiles beside a line that moved.
    pub fn resize_tiles(
        &mut self,
        grid: &str,
        places: Vec<(String, Place)>,
        titles: String,
        by: By,
    ) -> Result<(), String> {
        self.act_by(by, None, Vec::new(), Redo::NoWords, |screen| {
            for (tile, place) in places {
                let grid = grid.to_owned();
                screen.tile_mut(&TileKey { grid, tile })?.place = place;
            }
            Ok(("resize", titles))
        })
    }

    /// The tile goes to another grid: to the same cells where they are free, else to the first free
    /// place of its size. Answers the tile there.
    pub fn send_tile(
        &mut self,
        key: &TileKey,
        to: &str,
        drafts: impl Iterator<Item = TileKey>,
    ) -> Result<TileKey, String> {
        let mut sent = TileKey {
            grid: to.to_owned(),
            tile: key.tile.clone(),
        };
        // A copied grid can have the same tile and tab ids, even after the copy was
        // removed. Its settings can still be waiting in recovery. Undo also needs its keys.
        let drafts: std::collections::HashSet<_> = drafts.collect();
        let owner = self.owners.get(key).unwrap_or(key);
        let taken = |dest: &TileKey| {
            self.tile(dest).is_some()
                || drafts.contains(dest)
                || self.owners.get(dest).is_some_and(|held| held != owner)
        };
        if taken(&sent) {
            sent.tile = new_id();
            if taken(&sent) {
                return Err("This tile already has settings here. Try moving it again.".to_owned());
            }
        }
        let moves = vec![(key.clone(), sent.clone())];
        self.act_by(By::Pointer, None, moves, Redo::NoWords, |screen| {
            let from = &mut screen.grid_mut(&key.grid)?.tiles;
            let at = from.iter().position(|tile| tile.id == key.tile);
            let mut tile = from.remove(at.ok_or_else(gone)?);
            let grid = screen.grid_mut(to)?;
            tile.id.clone_from(&sent.tile);
            tile.place = grid.room_for(tile.place);
            let title = quoted(tile.title());
            grid.tiles.push(tile);
            Ok(("move", title))
        })?;
        Ok(sent)
    }

    pub fn swap_tiles(&mut self, a: &TileKey, b: &TileKey, titles: String) -> Result<(), String> {
        self.act(None, Redo::NoWords, |screen| {
            let first = screen.tile_mut(a)?.place;
            let second = std::mem::replace(&mut screen.tile_mut(b)?.place, first);
            screen.tile_mut(a)?.place = second;
            Ok(("swap", titles))
        })
    }

    pub fn remove_tab(&mut self, key: &TabKey) -> Result<Option<String>, String> {
        let mut next = None;
        let shows = Selection {
            tile: key.tile.clone(),
            tab: Some(key.tab.clone()),
            title: None,
        };
        self.act(Some(shows), Redo::NoWords, |screen| {
            let (tile, at) = screen.tab_mut(key)?;
            let closed = tile.tabs.remove(at);
            let beside = tile.tabs.get(at).or(tile.tabs.last());
            next = beside.map(|tab| tab.id.clone());
            Ok(("remove", format!("tab {}", quoted(closed.kind.title()))))
        })?;
        Ok(next)
    }

    pub fn move_tab(&mut self, key: &TabKey, later: bool) -> Result<(), String> {
        self.act(None, Redo::NoWords, |screen| {
            let (tile, at) = screen.tab_mut(key)?;
            let title = quoted(tile.tabs[at].kind.title());
            let to = if later { at + 1 } else { at.saturating_sub(1) };
            if to < tile.tabs.len() {
                tile.tabs.swap(at, to);
            }
            Ok(("move", format!("tab {title}")))
        })
    }

    pub fn set_kind(&mut self, key: &TabKey, was: &Kind, mut to: Kind) -> Result<(), String> {
        let redo = section_words([&to]);
        self.act(None, redo, |screen| {
            let (tile, at) = screen.tab_mut(key)?;
            if tile.tabs[at].kind != *was {
                return Err(CHANGED.to_owned());
            }
            refuse_same(tile, &to, Some(&key.tab))?;
            let mut told = ("change", String::new());
            if let (Kind::Entry(old), Kind::Entry(pin)) = (was, &mut to) {
                pin.later.clone_from(&old.later);
                told = ("replace", quoted(&pin.name));
            }
            tile.tabs[at].kind = to;
            if told.1.is_empty() {
                told.1 = format!("settings for {}", quoted(tile.tabs[at].kind.title()));
            }
            Ok(told)
        })
    }
}

// A section can name a heading or path that does not exist in any note yet.
fn section_words<'a>(tabs: impl IntoIterator<Item = &'a Kind>) -> Redo {
    let sections = tabs
        .into_iter()
        .filter_map(|kind| match kind {
            Kind::Section(section) => Some(match &section.target {
                super::Target::ThisSession => section.heading.clone(),
                super::Target::Note(path) => format!("{path}\n{}", section.heading),
            }),
            _ => None,
        })
        .collect::<Vec<_>>();
    if sections.is_empty() {
        Redo::NoWords
    } else {
        Redo::copy(sections.join("\n"))
    }
}

fn refuse_same(tile: &Tile, kind: &Kind, except: Option<&str>) -> Result<(), String> {
    let mut others = tile.tabs.iter().filter(|tab| Some(&*tab.id) != except);
    let what = match kind {
        Kind::Entry(_) => "entry",
        _ => "section",
    };
    let same = |tab: &Tab| match (&tab.kind, kind) {
        (Kind::Entry(held), Kind::Entry(pin)) => held.entry == pin.entry,
        (Kind::Section(held), Kind::Section(section)) => held.same(section),
        _ => false,
    };
    match others.any(same) {
        true => Err(format!("This {what} is already in the tile.")),
        false => Ok(()),
    }
}

fn named(name: &str) -> Result<&str, String> {
    let name = name.trim();
    match name.is_empty() {
        true => Err("Give it a name.".to_owned()),
        false => Ok(name),
    }
}

fn free_name(grids: &[Arc<Grid>], mut names: impl Iterator<Item = String>) -> String {
    let taken = |name: &String| grids.iter().any(|grid| grid.name == *name);
    names.find(|name| !taken(name)).expect("a free name")
}

fn quoted(name: impl std::fmt::Display) -> String {
    format!("“{name}”")
}

fn past(verb: &str) -> &'static str {
    match verb {
        "add" => "Added",
        "move" => "Moved",
        "pin" => "Pinned",
        PUT_BACK => "Put back",
        "remove" | "remove tile" => "Removed",
        "rename" => "Renamed",
        "replace" => "Replaced",
        "resize" => "Resized",
        "swap" => "Swapped",
        _ => "Changed",
    }
}

fn parts(object: &str) -> impl Iterator<Item = (&str, &str)> {
    object.lines().filter_map(|line| line.split_once('\t'))
}

impl DmScreen {
    /// Play shows one grid. Other names can be in a closed menu.
    /// An absent tab leaves a visible gap in its strip, unlike a hidden tab.
    pub fn shows_layout(owner: &str, shown: Option<&ShownGrid>, kept: &Kept) -> bool {
        if owner == BUILT_IN {
            return true;
        }
        let Some(shown) = shown else { return false };
        // Both the whole layout and the order have no single grid to show.
        let mut changes = parts(owner).peekable();
        changes.peek().is_some()
            && changes.all(|(grid, part)| {
                if grid != shown.grid.id {
                    return false;
                }
                let Some(tile) = part.strip_prefix('#') else {
                    return true;
                };
                let Some((tile, tab)) = tile.split_once('\t') else {
                    return true;
                };
                shown.grid.tile(tile).is_some_and(|held| {
                    let current = held.selected(kept.tab(shown.campaign, &shown.key(tile)));
                    held.tab(tab).is_none() || current.is_some_and(|shown| shown.id == tab)
                })
            })
    }
}

fn overlap(a: &str, b: &str) -> bool {
    let same = |(grid, part)| {
        let mut others = parts(b).filter(|(other, _)| *other == grid);
        others.any(|(_, other)| other == part || other == ALL || part == ALL)
    };
    a == ALL || b == ALL || parts(a).any(same)
}

/// The grid that changed, its part before and after, and where a tile's change was made.
/// `orders` has the places of the grids on both sides.
fn between<'a>(
    before: &'a Screen,
    after: &'a Screen,
    orders: [&[String]; 2],
) -> (String, Part, Part, Option<(&'a Tile, String)>) {
    let only = |screen: &'a Screen, other: &Screen| {
        let mut grids = screen.grids.iter();
        grids.find(|grid| other.grid(&grid.id).is_none())
    };
    if let Some(grid) = only(after, before) {
        let new = Part::Grid(Some(Arc::clone(grid)));
        return (grid.id.clone(), Part::Grid(None), new, None);
    }
    if let Some(grid) = only(before, after) {
        let old = Part::Grid(Some(Arc::clone(grid)));
        return (grid.id.clone(), old, Part::Grid(None), None);
    }
    let mut pairs = before.grids.iter().zip(&after.grids);
    let (old, new) = pairs.find(|(old, new)| old != new).expect("a change");
    if old.id != new.id {
        let [before, after] = orders.map(|order| Part::Order(order.to_vec()));
        return ("the order of the grids".to_owned(), before, after, None);
    }
    if old.name != new.name {
        let [was, now] = [old, new].map(|grid| Part::Name(grid.name.clone()));
        return (old.id.clone(), was, now, None);
    }
    let pairs = before.grids.iter().zip(&after.grids);
    let key = |grid: &Grid, tile: &Tile| TileKey {
        grid: grid.id.clone(),
        tile: tile.id.clone(),
    };
    let (mut changed, mut added) = (Vec::new(), Vec::new());
    for (old, new) in pairs.filter(|(old, new)| old != new) {
        let tiles = old.tiles.iter();
        let tiles = tiles.filter(|tile| new.tile(&tile.id) != Some(*tile));
        changed.extend(tiles.map(|tile| (key(old, tile), tile)));
        let tiles = new.tiles.iter();
        let tiles = tiles.filter(|tile| old.tile(&tile.id).is_none());
        added.extend(tiles.map(|tile| (key(new, tile), tile)));
    }
    let (at, tile) = added.first().or(changed.first()).expect("the changed tile");
    let (at, tile) = (at.clone(), after.tile(at).unwrap_or(*tile));
    let keys: Vec<_> = changed
        .into_iter()
        .chain(added)
        .map(|(key, _)| key)
        .collect();
    let part = |screen: &Screen| {
        let tiles = keys.iter().map(|key| {
            let tiles = screen.grid(&key.grid).map_or(&[][..], |grid| &grid.tiles);
            let at = tiles.iter().position(|tile| tile.id == key.tile);
            (key.clone(), at.map(|at| (at, tiles[at].clone())))
        });
        let mut tiles: Vec<_> = tiles.collect();
        // A tile goes in after the ones before it.
        tiles.sort_by_key(|(_, tile)| tile.as_ref().map(|(at, _)| *at));
        Part::Tiles(tiles)
    };
    let label = after.label(&at.grid).unwrap_or_default();
    (at.grid, part(before), part(after), Some((tile, label)))
}
