//! The forms that a close or a crash left unsaved: each opens again at its own object.
use super::super::{Loaded, State, arrange, show_grid, shown};
use super::{Field, SettingsKind, Value, open};
use crate::gui::{DiscardedDraft, DraftId, SplatRoot, pages::screen::tabs};
use crate::screen::{DmScreen, Tile};
use crate::unsaved::CloseWork;
use splat_content::recovery;
use uuid::Uuid;

/// Where the field's object is now, for the DM, and why its form cannot open.
fn locate(field: &Field, screen: &DmScreen) -> (String, Option<&'static str>) {
    let read = screen.screen().ok();
    let mut named = read.into_iter().flat_map(|screen| screen.named_grids());
    let grid = named.find(|(grid, _)| grid.id == *field.grid());
    let name = grid.as_ref().map_or(field.grid(), |(_, name)| name);
    let place = |id: &str| {
        let tiles = grid.as_ref().map(|(grid, _)| grid.reading_order());
        let at = tiles
            .as_ref()
            .and_then(|tiles| tiles.iter().position(|tile| tile.id == id));
        let tile: Option<&Tile> = at.and_then(|at| Some(tiles?[at]));
        let words = match at {
            Some(at) => format!("Tile {}", at + 1),
            None => format!("Missing tile {id}"),
        };
        (words, tile)
    };
    let mut gone = None;
    let label = match field {
        Field::Name(_) => "Grid name".to_owned(),
        Field::NewSection(_) => "New section tile".to_owned(),
        Field::NewQuick(_) => "New quick actions tile".to_owned(),
        Field::AddSection(_, tile) => {
            let (words, tile) = place(tile);
            gone = tile.is_none().then_some(NO_TILE);
            format!("{words} · New section tab")
        }
        Field::Tab(_, tile, tab, kind) => {
            let (words, tile) = place(tile);
            let at = tile.and_then(|tile| tile.tabs.iter().position(|held| held.id == *tab));
            let words = match (tile, at) {
                (Some(tile), Some(_)) if tile.tabs.len() == 1 => words,
                (_, Some(at)) => format!("{words} · Tab {}", at + 1),
                (_, None) => format!("{words} · Tab {tab}"),
            };
            let now = tile.and_then(|tile| SettingsKind::of(&tile.tabs[at?].kind));
            gone = if tile.is_none() {
                Some(NO_TILE)
            } else if now != Some(*kind) {
                Some("Restore the original tab in DM screen.json to open the draft.")
            } else {
                None
            };
            match kind {
                SettingsKind::Section => format!("{words} · Section settings"),
                SettingsKind::QuickActions => format!("{words} · Quick actions"),
            }
        }
    };
    let why = if read.is_none() {
        Some("Fix DM screen.json to open this draft.")
    } else if grid.is_none() {
        Some("Restore this grid in DM screen.json to open the draft.")
    } else {
        gone
    };
    (format!("DM screen · {name} · {label}"), why)
}

const NO_TILE: &str = "Restore this tile in DM screen.json to open the draft.";

fn durable(field: &Field) -> bool {
    !matches!(field, Field::Name(_))
}

impl State {
    fn loaded_for(&mut self, campaign: Uuid) -> Option<&mut Loaded> {
        (self.loaded.as_mut()).filter(|loaded| loaded.campaign == Some(campaign))
    }

    /// The unsaved forms, for the menu of saved drafts.
    pub(crate) fn draft_fields(
        &self,
        campaign: Uuid,
        screen: &DmScreen,
    ) -> impl Iterator<Item = (String, CloseWork)> {
        let loaded = self.loaded.as_ref();
        let loaded = loaded.filter(|loaded| loaded.campaign == Some(campaign));
        let fields = loaded.into_iter().flat_map(|loaded| loaded.edits.keys());
        fields.filter(|field| durable(field)).map(move |field| {
            let (label, why) = locate(field, screen);
            let (asked, title) = (field.clone(), label.clone());
            let resume = move |root: &mut SplatRoot| match why {
                Some(why) => review(root, campaign, &asked, title.clone(), why),
                None => {
                    if let Some(loaded) = root.pages.screen.loaded_for(campaign) {
                        loaded.resume = Some(asked.clone());
                        root.app.page = crate::Page::Screen;
                    }
                }
            };
            let key = recovery::key::SCREEN_SETTINGS;
            let work = CloseWork::local("DM screen", key, format!("{field:?}"), resume);
            match why {
                Some(why) => (format!("Review {label}"), work.review(why)),
                None => (label, work),
            }
        })
    }

    pub(crate) fn recover(&mut self, drafts: &mut recovery::Drafts) {
        let campaign = drafts.campaign();
        let Some(loaded) = self
            .loaded
            .as_mut()
            .filter(|loaded| loaded.campaign == campaign)
        else {
            return;
        };
        let kind = recovery::Kind::SCREEN_SETTINGS;
        let (draft, saved) =
            drafts.claim::<Vec<(Field, (Value, Value))>>(&loaded.draft_editor, kind);
        for (field, edit) in saved.into_iter().flatten() {
            loaded.edits.entry(field).or_insert(edit);
        }
        let edits = loaded.edits.iter().filter(|(field, _)| durable(field));
        let edits: Vec<_> = edits.collect();
        draft.changes(drafts, !edits.is_empty(), || edits);
    }
}

/// Open the draft that a menu asked for, once the menu let go of the keyboard.
pub(in crate::gui::pages::screen) fn open_draft(
    root: &mut SplatRoot,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<SplatRoot>,
) {
    let loaded = root.pages.screen.loaded();
    let (Some(field), Some(campaign)) = (loaded.resume.take(), loaded.campaign) else {
        return;
    };
    show_grid(root, campaign, field.grid());
    arrange::set(root, true, window, cx);
    if shown(root).is_some_and(|shown| shown.grid.id == *field.grid())
        && field
            .tab_key()
            .is_none_or(|key| tabs::choose(root, &key, window, cx))
    {
        open(root, field, true, window, cx);
    }
    if root.pages.screen.form.is_none() {
        let words = "Check DM screen.json, then reopen the draft.".to_owned();
        root.pages.screen.arrange.hint = Some(arrange::Hint::Layout(words));
    }
}

/// Show the words of a draft whose object is gone, to copy or to discard.
fn review(root: &mut SplatRoot, campaign: Uuid, field: &Field, label: String, why: &str) {
    let loaded = root.pages.screen.loaded_for(campaign);
    let Some(edit) = loaded.and_then(|loaded| loaded.edits.get(field).cloned()) else {
        return;
    };
    let words = match &edit.1 {
        Value::Name(name) => name.clone(),
        Value::Section(section) => section.draft_words(),
        Value::Quick(actions) => {
            let lines = actions.iter();
            let lines = lines.map(|action| format!("{} · {}", action.tracker, action.words()));
            lines.collect::<Vec<_>>().join("\n")
        }
    };
    let field = field.clone();
    let id = DraftId::Screen(format!("{field:?}"));
    root.review_draft(id, label, why.to_owned(), words, move |root| {
        locate(&field, &root.app.screen).1?;
        let edits = &mut root.pages.screen.loaded_for(campaign)?.edits;
        if edits.get(&field) != Some(&edit) {
            return None;
        }
        edits.remove(&field);
        let (owner, restored, edit) = (field.clone(), field.clone(), edit.clone());
        Some(DiscardedDraft::new(
            move |_, pages| {
                let loaded = pages.screen.loaded.as_ref();
                let loaded = loaded.filter(|loaded| loaded.campaign == Some(campaign));
                loaded.is_some_and(|loaded| !loaded.edits.contains_key(&owner))
            },
            move |_, pages| {
                let loaded = pages.screen.loaded_for(campaign);
                let put = |loaded: &mut Loaded| {
                    loaded.edits.insert(restored.clone(), edit.clone());
                };
                loaded.map(put).is_some()
            },
        ))
    });
}
