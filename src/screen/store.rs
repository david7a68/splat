//! The campaign's DM screen as its file holds it now, and the acts that change it.
use super::file::{self, Screen};
use super::{Clash, Grid, Kept, Kind, Place, Tab, Tile, new_id};
use crate::design::Acts;
use crate::design::memo::{Changed, Revised, Revision};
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

#[cfg(test)]
pub(crate) const ASKS_FOR_ITS_WAKE: &str = file!();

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

    #[cfg(test)]
    pub(crate) fn go_to_its_wake(&mut self) -> bool {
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
    pub(crate) fn grid(&self, id: &str) -> Option<&Arc<Grid>> {
        self.grids.iter().find(|grid| grid.id == id)
    }

    pub(crate) fn named_grids(&self) -> impl Iterator<Item = (&Grid, String)> {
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
        let sorted = |screen: &Self| {
            let mut screen = screen.clone();
            for grid in &mut screen.grids {
                Arc::make_mut(grid).tiles.sort_by(|a, b| a.id.cmp(&b.id));
            }
            screen
        };
        sorted(self) == sorted(other)
    }
}

fn read_or_built_in(bytes: Option<&[u8]>) -> Result<Screen, Unreadable> {
    bytes.map_or_else(|| Ok(file::built_in()), file::read)
}

fn gone() -> String {
    "It is no longer in DM screen.json.".to_owned()
}

/// What an act makes of the file, before the write.
struct Made {
    next: Screen,
    grid: String,
    was: Was,
    words: String,
    label: String,
    /// The object of the result: a grid and the tiles that changed, its name, or all of it.
    object: String,
}

enum Was {
    Name(String),
    Tiles(Vec<(String, Option<(usize, Tile)>)>),
    Removed(Arc<Grid>),
    Added,
    Order(Vec<String>),
}

pub type Selection = (TileKey, Option<String>);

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
    revision: Revised<u64>,
    pub acts: Acts<DmScreen>,
    /// The screens of the campaigns that were open before, with their results.
    others: HashMap<PathBuf, DmScreen>,
    pub select: Option<(TileKey, Option<String>, bool)>,
    /// The page goes to this tile. `Show` in the result of a pin asks for it.
    pub show: Option<TileKey>,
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
            revision: Revised::new(0),
            acts: Acts::default(),
            others: HashMap::new(),
            select: None,
            show: None,
        }
    }
}

impl DmScreen {
    pub fn follow(&mut self, root: Option<&Path>, shown: bool, look: bool, ctx: &StateContext) {
        if root != self.root.as_deref() {
            let mut old = std::mem::take(self);
            old.acts.clear();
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
    }

    /// Take the file as it is now. A change that Splat did not make ends every result.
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
            self.acts.clear();
            self.original = None;
            self.order.clear();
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

    pub fn file(&self) -> Option<PathBuf> {
        Some(self.root.as_ref()?.join(FILE))
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn follower_to_its_wake(&mut self) -> bool {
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
        self.displayed().ok()?.grid(&key.grid)?.tile(&key.tile)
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
        let (grid, was, place) = between(before, &next);
        let place = place.map_or_else(String::new, |(tile, grid)| match verb {
            "pin" => {
                let mut tabs = tile.tabs.iter().rev().skip(1).rev();
                let with = tabs.next().map(|tab| quoted(tab.kind.title()));
                let with = with
                    .map(|title| format!(" with {title}"))
                    .unwrap_or_default();
                format!(" to the DM screen,{with} in {grid}")
            }
            _ => {
                let Place { col, row, .. } = tile.place;
                format!(" in {grid}, column {}, row {}", col + 1, row + 1)
            }
        });
        let parts = match &was {
            Was::Name(_) => "\nname".to_owned(),
            Was::Tiles(tiles) => tiles.iter().map(|(id, _)| format!("\n#{id}")).collect(),
            Was::Added | Was::Removed(..) | Was::Order(_) => "\n*".to_owned(),
        };
        let label = match verb {
            "change" => format!("Undo change to {object}"),
            verb => format!("Undo {verb} {object}"),
        };
        let short = format!("{} {object}.", past(verb));
        let words =
            if verb == "remove tile" && !self.acts.newest_first().any(|act| act.words == short) {
                short
            } else {
                format!("{} {object}{place}.", past(verb))
            };
        Ok(Some(Made {
            object: format!("{grid}{parts}"),
            words,
            next,
            grid,
            was,
            label,
        }))
    }

    /// Make a change and keep its result. An Undo shows the tab in `shows` again.
    fn act(
        &mut self,
        shows: Option<Selection>,
        change: impl FnOnce(&mut Screen) -> Result<(&'static str, String), String>,
    ) -> Result<(), String> {
        self.fresh()?;
        let Some(made) = self.make(change)? else {
            return Ok(());
        };
        let before = self.read.clone().map_err(|why| why.headline())?;
        let original = self.bytes.clone();
        self.save(Some(file::write(&made.next)))?;
        self.original.get_or_insert(original);
        for grid in before.grids.iter().chain(&made.next.grids) {
            if !self.order.contains(&grid.id) {
                self.order.push(grid.id.clone());
            }
        }
        self.follow_order(&made.next);
        let stale = self.acts.newest_first();
        let stale = stale.filter(|act| overlap(&act.object, &made.object));
        for object in stale.map(|act| act.object.clone()).collect::<Vec<_>>() {
            self.acts.changed(object);
        }
        let Made { grid, was, .. } = made;
        self.acts
            .done(made.object, made.words, made.label, move |screen| {
                screen.put_back(&grid, &was, shows.clone())
            });
        Ok(())
    }

    fn put_back(&mut self, id: &str, was: &Was, shows: Option<Selection>) -> Result<(), String> {
        let nothing = |screen: &mut Self| {
            screen.acts.clear();
            Err("Nothing was put back. DM screen.json changed since.".to_owned())
        };
        match self.fresh() {
            Err(why) if why == CHANGED => return nothing(self),
            Err(why) => return Err(format!("Splat could not put DM screen.json back. {why}")),
            Ok(()) => {}
        }
        let shows = shows.map(|(key, tab)| {
            let shown = tab.as_ref().map(|tab| key.with(tab));
            let restored = shown.is_some_and(|key| self.tab(&key).is_none());
            (key, tab, restored)
        });
        let mut next = self.read.clone().map_err(|why| why.headline())?;
        match was {
            Was::Name(name) => next.grid_mut(id)?.name.clone_from(name),
            Was::Added if next.grids.len() == 1 => {
                return Err("The DM screen needs one grid. Add a grid and try Undo again.".into());
            }
            Was::Added => next.grids.retain(|grid| grid.id != id),
            Was::Order(order) => {
                let place = |grid: &Arc<Grid>| order.iter().position(|id| *id == grid.id);
                next.grids
                    .sort_by_key(|grid| place(grid).unwrap_or(order.len()));
            }
            Was::Removed(grid) => {
                let place = |id: &str| self.order.iter().position(|other| other == id);
                let before = |other: &Arc<Grid>| place(&other.id) < place(id);
                let at = next.grids.partition_point(before);
                next.grids.insert(at, Arc::clone(grid));
            }
            Was::Tiles(tiles) => {
                let now = &mut next.grid_mut(id)?.tiles;
                now.retain(|tile| tiles.iter().all(|(id, _)| *id != tile.id));
                for (at, tile) in tiles.iter().filter_map(|(_, was)| was.as_ref()) {
                    now.insert((*at).min(now.len()), tile.clone());
                }
            }
        }
        next.check(true)?;
        let original = self
            .original
            .clone()
            .filter(|bytes| read_or_built_in(bytes.as_deref()).is_ok_and(|was| was.same_as(&next)));
        let bytes = original.unwrap_or_else(|| Some(file::write(&next)));
        match self.save(bytes) {
            Err(why) if why == CHANGED => nothing(self),
            Err(why) => Err(why.replace(NOT_SAVED, "Splat could not put DM screen.json back.")),
            Ok(()) => {
                self.follow_order(&next);
                self.select = shows;
                Ok(())
            }
        }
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
        self.act(None, |screen| {
            screen.grids.push(Arc::new(Grid::new(&id, name)));
            Ok(("add", quoted(name)))
        })?;
        Ok(id)
    }

    /// A second grid with the same tiles, at the end.
    pub fn copy_grid(&mut self, of: &str) -> Result<String, String> {
        let id = new_id();
        self.act(None, |screen| {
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
        self.act(None, |screen| {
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

    pub fn rename_grid(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = named(name)?;
        self.act(None, |screen| {
            name.clone_into(&mut screen.grid_mut(id)?.name);
            Ok(("rename", quoted(screen.label(id)?)))
        })
    }

    pub fn remove_grid(&mut self, id: &str) -> Result<(), String> {
        self.act(None, |screen| {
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
        self.act(shows, |screen| screen.add(grid, new))
    }

    /// The grid that `add` makes. Nothing is written.
    pub fn try_add(&self, grid: &str, new: New) -> Option<Arc<Grid>> {
        let made = self.make(|screen| screen.add(grid, new)).ok()??;
        made.next.grid(grid).cloned()
    }

    pub fn remove_tile(&mut self, key: &TileKey) -> Result<(), String> {
        self.act(None, |screen| {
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

    pub fn place_tile(&mut self, key: &TileKey, to: Place) -> Result<(), String> {
        self.act(None, |screen| {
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
    ) -> Result<(), String> {
        self.act(None, |screen| {
            for (tile, place) in places {
                let grid = grid.to_owned();
                screen.tile_mut(&TileKey { grid, tile })?.place = place;
            }
            Ok(("resize", titles))
        })
    }

    pub fn swap_tiles(&mut self, a: &TileKey, b: &TileKey, titles: String) -> Result<(), String> {
        self.act(None, |screen| {
            let first = screen.tile_mut(a)?.place;
            let second = std::mem::replace(&mut screen.tile_mut(b)?.place, first);
            screen.tile_mut(a)?.place = second;
            Ok(("swap", titles))
        })
    }

    pub fn remove_tab(&mut self, key: &TabKey) -> Result<Option<String>, String> {
        let mut next = None;
        let shows = (key.tile.clone(), Some(key.tab.clone()));
        self.act(Some(shows), |screen| {
            let (tile, at) = screen.tab_mut(key)?;
            let closed = tile.tabs.remove(at);
            let beside = tile.tabs.get(at).or(tile.tabs.last());
            next = beside.map(|tab| tab.id.clone());
            Ok(("remove", format!("tab {}", quoted(closed.kind.title()))))
        })?;
        Ok(next)
    }

    pub fn move_tab(&mut self, key: &TabKey, later: bool) -> Result<(), String> {
        self.act(None, |screen| {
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
        self.act(None, |screen| {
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
        "remove" | "remove tile" => "Removed",
        "rename" => "Renamed",
        "replace" => "Replaced",
        "resize" => "Resized",
        "swap" => "Swapped",
        _ => "Changed",
    }
}

fn overlap(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.lines(), b.lines());
    let same_grid = a.next() == b.next();
    let b: Vec<_> = b.collect();
    same_grid && (b.contains(&"*") || a.any(|part| part == "*" || b.contains(&part)))
}

/// What an Undo of the change puts back, and where a tile's change was made.
fn between<'a>(before: &'a Screen, after: &'a Screen) -> (String, Was, Option<(&'a Tile, String)>) {
    if after.grids.len() > before.grids.len() {
        let grid = &after.grids[before.grids.len()];
        return (grid.id.clone(), Was::Added, None);
    }
    let pairs = before.grids.iter().enumerate();
    let mut changed = pairs.filter(|(at, grid)| after.grids.get(*at) != Some(*grid));
    let (at, old) = changed.next().expect("a change");
    if before.grids.len() > after.grids.len() {
        return (old.id.clone(), Was::Removed(Arc::clone(old)), None);
    }
    let new = &after.grids[at];
    if old.id != new.id {
        let order = before.grids.iter().map(|grid| grid.id.clone()).collect();
        return ("the order of the grids".to_owned(), Was::Order(order), None);
    }
    if old.name != new.name {
        let was = Was::Name(old.name.clone());
        return (old.id.clone(), was, None);
    }
    let mut tiles: Vec<_> = (old.tiles.iter().enumerate())
        .filter(|(_, tile)| new.tile(&tile.id) != Some(*tile))
        .map(|(at, tile)| (tile.id.clone(), Some((at, tile.clone()))))
        .collect();
    let added = new.tiles.iter().filter(|tile| old.tile(&tile.id).is_none());
    tiles.extend(added.map(|tile| (tile.id.clone(), None)));
    let added = tiles.iter().find(|(_, was)| was.is_none());
    let (shown, _) = added.unwrap_or(&tiles[0]);
    let tile = new.tile(shown).or(old.tile(shown));
    let tile = tile.expect("the changed tile");
    let grid = after.label(&old.id).unwrap_or_default();
    (old.id.clone(), Was::Tiles(tiles), Some((tile, grid)))
}
