//! The campaign's DM screen as its file holds it now, and the acts that change it.
use super::file::{self, Screen};
use super::{Clash, Grid, Kept, Kind, Pin, Place, Tab, Tile, new_id};
use crate::design::Acts;
use crate::design::memo::{Changed, Revised, Revision};
use crate::state_context::StateContext;
use splat_campaign::file_batch::{OwnFile, Refusal, Written, remove_read, write};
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

/// When a page looks at its files again: each second while it is shown.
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
    NotPlayed,
    Fault(Unreadable),
    Grid(ShownGrid),
}

/// The grid that the page shows, and the names of all grids.
#[derive(Clone)]
pub struct ShownGrid {
    pub campaign: Uuid,
    pub at: usize,
    pub grid: Arc<Grid>,
    /// Each grid's id and label.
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

    /// The tiles in reading order.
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

impl Screen {
    pub(crate) fn grid(&self, id: &str) -> Option<&Arc<Grid>> {
        self.grids.iter().find(|grid| grid.id == id)
    }

    /// Each grid with its label: all have a number when two share a name.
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

    fn grid_mut(&mut self, id: &str) -> Result<&mut Grid, String> {
        let grid = self.grids.iter_mut().find(|grid| grid.id == id);
        grid.map(Arc::make_mut).ok_or_else(gone)
    }

    fn tile_mut(&mut self, key: &TileKey) -> Result<&mut Tile, String> {
        let tiles = &mut self.grid_mut(&key.grid)?.tiles;
        tiles
            .iter_mut()
            .find(|tile| tile.id == key.tile)
            .ok_or_else(gone)
    }

    /// The tile of a tab, and the tab's place in it.
    fn tab_mut(&mut self, key: &TabKey) -> Result<(&mut Tile, usize), String> {
        let tile = self.tile_mut(&key.tile)?;
        let at = tile.tabs.iter().position(|tab| tab.id == key.tab);
        Ok((tile, at.ok_or_else(gone)?))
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

    /// Equal but for the order of the tiles.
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

fn gone() -> String {
    "It is no longer in DM screen.json.".to_owned()
}

/// What an act changed on one grid, to put back.
enum Was {
    Name(String),
    /// Each tile changed, by id, with its place in the file and itself before the act.
    Tiles(Vec<(String, Option<(usize, Tile)>)>),
    Removed(usize, Arc<Grid>),
    Added,
}

/// The tab that a tile shows, if any was chosen.
pub type Selection = (TileKey, Option<String>);

pub struct DmScreen {
    root: Option<PathBuf>,
    read: Result<Screen, Unreadable>,
    /// The built-in screen in place of a file that cannot be read.
    temporary: Option<Screen>,
    /// The file's bytes as read or written last; none when there is no file.
    bytes: Option<Vec<u8>>,
    /// The bytes before the first act, which the last Undo writes back as they were.
    original: Option<Option<Vec<u8>>>,
    follow: Follow,
    revision: Revised<u64>,
    pub acts: Acts<DmScreen>,
    /// The tab that an Undo shows again, and whether the Undo put it back. The page takes it.
    pub select: Option<(TileKey, Option<String>, bool)>,
}

impl Default for DmScreen {
    fn default() -> Self {
        Self {
            root: None,
            read: Ok(file::built_in()),
            temporary: None,
            bytes: None,
            original: None,
            follow: Follow::default(),
            revision: Revised::new(0),
            acts: Acts::default(),
            select: None,
        }
    }
}

impl DmScreen {
    pub fn follow(&mut self, root: Option<&Path>, shown: bool, look: bool, ctx: &StateContext) {
        if root != self.root.as_deref() {
            *self = Self {
                root: root.map(Path::to_path_buf),
                ..Self::default()
            };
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
            self.take(bytes);
        } else if self.read.is_err() {
            self.take(bytes);
        }
    }

    fn take(&mut self, bytes: Option<Vec<u8>>) {
        let read = match &bytes {
            Some(bytes) => file::read(bytes),
            None => Ok(file::built_in()),
        };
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

    pub fn view(&self, campaign: Option<Uuid>, grid: bool, kept: &Kept) -> Option<View> {
        let campaign = campaign?;
        self.root.as_ref()?;
        if !grid {
            return Some(View::NotPlayed);
        }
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
        let seen = self.revision();
        self.read_file();
        match &self.read {
            Err(why) => Err(format!("{} {}", why.headline(), why.reason)),
            Ok(_) if self.revision() != seen => Err(CHANGED.to_owned()),
            Ok(_) => Ok(()),
        }
    }

    /// The one write of the file, only over the bytes read last.
    fn save(&mut self, bytes: Option<Vec<u8>>) -> Result<(), String> {
        let path = self.file().ok_or("No campaign is open.")?;
        let written = match (&bytes, &self.bytes) {
            (Some(bytes), was) => write(&path, was.as_deref(), bytes),
            (None, Some(was)) => remove_read(&path, was).forget_own(OwnFile::Undone),
            (None, None) => Written::Done(()),
        };
        let error = written.words(&path);
        let changed = matches!(
            &written,
            Written::Refused(Refusal::Changed | Refusal::Exists)
        );
        let Some(error) = error else {
            self.take(bytes);
            return Ok(());
        };
        self.read_file();
        Err(match changed {
            true => CHANGED.to_owned(),
            false => format!("{NOT_SAVED} {error}"),
        })
    }

    /// Make a change and keep its result: `change` answers the act's verb and its object. An
    /// Undo shows the tab in `shows` again.
    fn act(
        &mut self,
        shows: Option<Selection>,
        change: impl FnOnce(&mut Screen) -> Result<(&'static str, String), String>,
    ) -> Result<(), String> {
        self.fresh()?;
        let before = self.read.clone().map_err(|why| why.headline())?;
        let mut next = before.clone();
        let (verb, object) = change(&mut next)?;
        if next == before {
            return Ok(());
        }
        next.check(false)?;
        let (grid, was, place) = between(&before, &next);
        let original = self.original.take().unwrap_or_else(|| self.bytes.clone());
        self.save(Some(file::write(&next)))?;
        self.original = Some(original);

        // An act belongs to a grid and the tiles it changed, to its name, or to it all.
        let parts = match &was {
            Was::Name(_) => "\nname".to_owned(),
            Was::Tiles(tiles) => tiles.iter().map(|(id, _)| format!("\n#{id}")).collect(),
            Was::Added | Was::Removed(..) => "\n*".to_owned(),
        };
        let object_key = format!("{grid}{parts}");
        let stale = self.acts.newest_first();
        let stale = stale.filter(|act| overlap(&act.object, &object_key));
        for id in stale.map(|act| act.id).collect::<Vec<_>>() {
            self.acts.dismiss(id);
        }
        let mut words = format!("{} {object}.", past(verb));
        if self.acts.newest_first().any(|act| act.words == words) {
            words = format!("{} {object} in {place}.", past(verb));
        }
        let label = match verb {
            "change" => format!("Undo change to {object}"),
            verb => format!("Undo {verb} {object}"),
        };
        self.acts.done(object_key, words, label, move |screen| {
            screen.put_back(&grid, &was, shows.clone())
        });
        Ok(())
    }

    fn put_back(&mut self, id: &str, was: &Was, shows: Option<Selection>) -> Result<(), String> {
        let nothing = |screen: &mut Self| {
            screen.acts.clear();
            let words = "Nothing was put back. DM screen.json changed since.";
            screen.acts.refuse(words);
            Err(words.to_owned())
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
            Was::Removed(at, grid) => {
                let at = (*at).min(next.grids.len());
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
        let original = self.original.clone().filter(|bytes| {
            let was = bytes
                .as_ref()
                .map_or_else(|| Ok(file::built_in()), |b| file::read(b));
            was.is_ok_and(|was| was.same_as(&next))
        });
        let bytes = original.unwrap_or_else(|| Some(file::write(&next)));
        match self.save(bytes) {
            Err(why) if why == CHANGED => nothing(self),
            Err(why) => Err(why.replace(NOT_SAVED, "Splat could not put DM screen.json back.")),
            Ok(()) => {
                self.select = shows;
                Ok(())
            }
        }
    }

    pub fn add_grid(&mut self) -> Result<String, String> {
        let id = new_id();
        self.act(None, |screen| {
            let taken = |name: &String| screen.grids.iter().any(|grid| grid.name == *name);
            let mut names = (screen.grids.len() + 1..).map(|n| format!("Grid {n}"));
            let name = names.find(|name| !taken(name)).expect("a free name");
            screen.grids.push(Arc::new(Grid::new(&id, &name)));
            Ok(("add", quoted(name)))
        })?;
        Ok(id)
    }

    pub fn rename_grid(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give it a name.".to_owned());
        }
        self.act(None, |screen| {
            name.clone_into(&mut screen.grid_mut(id)?.name);
            Ok(("rename", quoted(name)))
        })
    }

    pub fn remove_grid(&mut self, id: &str) -> Result<(), String> {
        self.act(None, |screen| {
            if screen.grids.len() == 1 {
                return Err("The DM screen needs one grid.".to_owned());
            }
            let at = screen.grids.iter().position(|grid| grid.id == id);
            let removed = screen.grids.remove(at.ok_or_else(gone)?);
            Ok(("remove", format!("grid {}", quoted(&removed.name))))
        })
    }

    pub fn add_tile(&mut self, grid: &str, tile: Tile) -> Result<(), String> {
        self.act(None, |screen| {
            let object = quoted(tile.title());
            screen.grid_mut(grid)?.tiles.push(tile);
            Ok(("add", object))
        })
    }

    pub fn remove_tile(&mut self, key: &TileKey) -> Result<(), String> {
        self.act(None, |screen| {
            let object = format!("tile {}", quoted(screen.tile_mut(key)?.title()));
            let grid = screen.grid_mut(&key.grid)?;
            grid.tiles.retain(|tile| tile.id != key.tile);
            Ok(("remove", object))
        })
    }

    /// Move or resize a tile.
    pub fn place_tile(&mut self, key: &TileKey, to: Place) -> Result<(), String> {
        self.act(None, |screen| {
            let tile = screen.tile_mut(key)?;
            let resized = tile.place.span != to.span;
            tile.place = to;
            let verb = if resized { "resize" } else { "move" };
            Ok((verb, quoted(tile.title())))
        })
    }

    /// Change the places of two tiles. `titles` are theirs as the page shows them.
    pub fn swap_tiles(&mut self, a: &TileKey, b: &TileKey, titles: String) -> Result<(), String> {
        self.act(None, |screen| {
            let first = screen.tile_mut(a)?.place;
            let second = std::mem::replace(&mut screen.tile_mut(b)?.place, first);
            screen.tile_mut(a)?.place = second;
            Ok(("swap", titles))
        })
    }

    /// Give a part of a tile's place to a new tile.
    pub fn split_tile(&mut self, key: &TileKey, keep: Place, new: Tile) -> Result<(), String> {
        self.act(None, |screen| {
            let object = quoted(new.title());
            screen.tile_mut(key)?.place = keep;
            screen.grid_mut(&key.grid)?.tiles.push(new);
            Ok(("pin", object))
        })
    }

    /// A new last tab, and its key. `shown` is the tab that the tile shows now.
    pub fn add_tab(
        &mut self,
        key: &TileKey,
        kind: Kind,
        shown: Option<String>,
    ) -> Result<TabKey, String> {
        let id = new_id();
        self.act(Some((key.clone(), shown)), |screen| {
            let tile = screen.tile_mut(key)?;
            let mut verb = "add";
            if let Kind::Entry(pin) = &kind {
                refuse_same_entry(tile, pin, None)?;
                verb = "pin";
            }
            let object = quoted(kind.title());
            tile.tabs.push(Tab::new(&id, kind));
            Ok((verb, object))
        })?;
        Ok(key.with(&id))
    }

    /// Remove a tab. The answer is the tab to show in its place.
    pub fn remove_tab(&mut self, key: &TabKey) -> Result<Option<String>, String> {
        let mut next = None;
        let shows = (key.tile.clone(), Some(key.tab.clone()));
        self.act(Some(shows), |screen| {
            let (tile, at) = screen.tab_mut(key)?;
            let closed = tile.tabs.remove(at);
            next = tile
                .tabs
                .get(at)
                .or(tile.tabs.last())
                .map(|tab| tab.id.clone());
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

    /// Change a tab's settings, or the entry that it pins. `was` is what the DM saw.
    pub fn set_kind(&mut self, key: &TabKey, was: &Kind, mut to: Kind) -> Result<(), String> {
        self.act(None, |screen| {
            let (tile, at) = screen.tab_mut(key)?;
            if tile.tabs[at].kind != *was {
                return Err(CHANGED.to_owned());
            }
            let mut told = ("change", String::new());
            if let (Kind::Entry(old), Kind::Entry(pin)) = (was, &mut to) {
                refuse_same_entry(tile, pin, Some(&key.tab))?;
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

fn refuse_same_entry(tile: &Tile, pin: &Pin, except: Option<&str>) -> Result<(), String> {
    let mut others = tile.tabs.iter().filter(|tab| Some(&*tab.id) != except);
    if others.any(|tab| matches!(&tab.kind, Kind::Entry(held) if held.entry == pin.entry)) {
        return Err("This entry is already in the tile.".to_owned());
    }
    Ok(())
}

fn quoted(name: impl std::fmt::Display) -> String {
    format!("“{name}”")
}

fn past(verb: &str) -> &'static str {
    match verb {
        "add" => "Added",
        "move" => "Moved",
        "pin" => "Pinned",
        "remove" => "Removed",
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

/// The grid that an act changed, what was there before, and where it is, for the DM.
fn between(before: &Screen, after: &Screen) -> (String, Was, String) {
    let place = |at: usize, grid: &Grid| format!("{} · {}", at + 1, grid.name);
    if after.grids.len() > before.grids.len() {
        let at = before.grids.len();
        let grid = &after.grids[at];
        return (grid.id.clone(), Was::Added, place(at, grid));
    }
    let pairs = before.grids.iter().enumerate();
    let mut changed = pairs.filter(|(at, grid)| after.grids.get(*at) != Some(*grid));
    let (at, old) = changed.next().expect("a change");
    let in_grid = place(at, old);
    if before.grids.len() > after.grids.len() {
        return (old.id.clone(), Was::Removed(at, Arc::clone(old)), in_grid);
    }
    let new = &after.grids[at];
    if old.name != new.name {
        return (old.id.clone(), Was::Name(old.name.clone()), place(at, new));
    }
    let mut tiles: Vec<_> = (old.tiles.iter().enumerate())
        .filter(|(_, tile)| new.tile(&tile.id) != Some(*tile))
        .map(|(at, tile)| (tile.id.clone(), Some((at, tile.clone()))))
        .collect();
    let added = new.tiles.iter().filter(|tile| old.tile(&tile.id).is_none());
    tiles.extend(added.map(|tile| (tile.id.clone(), None)));
    let first = &tiles[0].0;
    let tile = new
        .tile(first)
        .or(old.tile(first))
        .expect("the changed tile");
    let (col, row) = (tile.place.col + 1, tile.place.row + 1);
    let words = format!("{in_grid}, column {col}, row {row}");
    (old.id.clone(), Was::Tiles(tiles), words)
}
