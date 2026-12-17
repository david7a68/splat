//! The views in a tile, in display order. Only this module can make a tab or resolve a
//! selection. An old preference can survive a file change, but a selected tab is always a
//! member of the current list.
use super::{Kind, PinRef, Span};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(String);

impl TabId {
    pub(super) fn new() -> Self {
        Self(crate::hermetic::new_uuid().to_string())
    }

    // A machine can read an old selection after another machine synced the converted file.
    pub(super) fn legacy_entry(reference: &PinRef) -> Self {
        Self(format!("entry:{}", reference.as_str()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    id: TabId,
    kind: Kind,
    extra: Map<String, Value>,
}

impl Tab {
    pub fn id(&self) -> &TabId {
        &self.id
    }

    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    pub(super) fn fields(&self) -> Map<String, Value> {
        let mut fields = self.kind.fields();
        fields.insert("id".to_owned(), Value::String(self.id.0.clone()));
        for (key, value) in &self.extra {
            fields.entry(key.clone()).or_insert_with(|| value.clone());
        }
        fields
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tabs(Arc<Vec<Tab>>);

/// A member of one list, with that list's order available for cycling.
pub struct SelectedTab<'a> {
    tabs: &'a [Tab],
    at: usize,
}

impl<'a> SelectedTab<'a> {
    pub fn tab(&self) -> &'a Tab {
        &self.tabs[self.at]
    }

    pub fn step(&self, by: isize) -> &'a Tab {
        let at = (self.at as isize + by).rem_euclid(self.tabs.len() as isize);
        &self.tabs[at as usize]
    }
}

/// One position in the tab list, measured from the tab's current place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMove {
    Earlier,
    Later,
}

impl Tabs {
    pub(super) fn single(kind: Kind) -> Self {
        Self::from_fields([("view".to_owned(), kind, Map::new())])
    }

    pub(super) fn from_fields(
        tabs: impl IntoIterator<Item = (String, Kind, Map<String, Value>)>,
    ) -> Self {
        let mut list = Self::default();
        for (id, kind, extra) in tabs {
            list.push_named(id, kind, extra);
        }
        list
    }

    pub fn as_slice(&self) -> &[Tab] {
        &self.0
    }

    pub fn get(&self, id: &TabId) -> Option<&Tab> {
        self.0.iter().find(|tab| &tab.id == id)
    }

    pub fn selected(&self, preferred: Option<&TabId>) -> Option<SelectedTab<'_>> {
        let tabs = self.as_slice();
        let at = preferred
            .and_then(|id| tabs.iter().position(|tab| tab.id() == id))
            .unwrap_or(0);
        tabs.get(at)?;
        Some(SelectedTab { tabs, at })
    }

    pub(super) fn push(&mut self, id: TabId, kind: Kind) -> TabId {
        self.push_named(id.0, kind, Map::new())
    }

    fn push_named(&mut self, id: String, kind: Kind, extra: Map<String, Value>) -> TabId {
        let id = super::file::unique(id, self.0.len(), |id| {
            self.0.iter().any(|tab| tab.id.0 == id)
        });
        let id = TabId(id);
        Arc::make_mut(&mut self.0).push(Tab {
            id: id.clone(),
            kind,
            extra,
        });
        id
    }

    pub(super) fn close(&mut self, id: &TabId) -> Option<(Tab, Option<TabId>)> {
        let at = self.0.iter().position(|tab| tab.id() == id)?;
        let tabs = Arc::make_mut(&mut self.0);
        let closed = tabs.remove(at);
        let next = tabs
            .get(at)
            .or_else(|| tabs.last())
            .map(|tab| tab.id.clone());
        Some((closed, next))
    }

    pub fn can_move(&self, id: &TabId, direction: TabMove) -> bool {
        self.move_positions(id, direction).is_some()
    }

    fn move_positions(&self, id: &TabId, direction: TabMove) -> Option<(usize, usize)> {
        let at = self.0.iter().position(|tab| tab.id() == id)?;
        let to = match direction {
            TabMove::Earlier => at.checked_sub(1)?,
            TabMove::Later => at + 1,
        };
        (to < self.0.len()).then_some((at, to))
    }

    pub(super) fn move_tab(&mut self, id: &TabId, direction: TabMove) -> Result<&Tab, super::Why> {
        let (at, to) = self
            .move_positions(id, direction)
            .ok_or(super::Why::NoChange)?;
        let tabs = Arc::make_mut(&mut self.0);
        tabs.swap(at, to);
        Ok(&tabs[to])
    }

    pub(super) fn replace_entry(
        &mut self,
        id: &TabId,
        mut pin: super::Pin,
    ) -> Result<(), super::Why> {
        if self.entry_ref_taken(&pin, Some(id)) {
            return Err(super::Why::Grid(super::grid::Refused::SameEntry));
        }
        let Some(Kind::Entry(previous)) = self.kind_mut(id) else {
            return Err(super::Why::NoChange);
        };
        pin.later = previous.later.clone();
        if *previous == pin {
            return Err(super::Why::NoChange);
        }
        *previous = pin;
        Ok(())
    }

    pub(super) fn entry_ref_taken(&self, pin: &super::Pin, except: Option<&TabId>) -> bool {
        self.0.iter().any(|tab| {
            Some(tab.id()) != except
                && matches!(tab.kind(), Kind::Entry(held) if held.entry == pin.entry)
        })
    }

    pub(super) fn kind_mut(&mut self, id: &TabId) -> Option<&mut Kind> {
        let tab = Arc::make_mut(&mut self.0)
            .iter_mut()
            .find(|tab| tab.id() == id)?;
        Some(&mut tab.kind)
    }

    pub fn has_lookup(&self) -> bool {
        self.0.iter().any(|tab| tab.kind.is_lookup())
    }

    pub fn entry(&self, index: &crate::lookup::ContentIndex, entry: super::Found) -> Option<&Tab> {
        use super::resolved::Resolved;
        self.0.iter().find(|tab| {
            matches!(&tab.kind, Kind::Entry(pin) if
                matches!(pin.entry.resolve(index), Resolved::One(held) if held.id() == entry.id()))
        })
    }

    pub fn has_strip(&self) -> bool {
        self.0.len() > 1
    }

    pub fn least(&self) -> Span {
        let minimum = if self.has_strip() {
            strip_span()
        } else {
            Span { cols: 1, rows: 1 }
        };
        self.0.iter().fold(minimum, |least, tab| {
            let body = tab.kind.spec().least;
            Span {
                cols: least.cols.max(body.cols),
                rows: least.rows.max(body.rows),
            }
        })
    }

    pub fn least_with(&self, body: Span) -> Span {
        let least = self.least();
        let strip = if self.0.is_empty() {
            Span { cols: 1, rows: 1 }
        } else {
            strip_span()
        };
        Span {
            cols: least.cols.max(body.cols).max(strip.cols),
            rows: least.rows.max(body.rows).max(strip.rows),
        }
    }
}

fn strip_span() -> Span {
    Span { cols: 3, rows: 2 }
}
