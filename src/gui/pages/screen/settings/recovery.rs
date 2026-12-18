//! Keep only edits. A new dialog always gets its own hold of the current target. If the
//! setting changed while away, let the usual refusal tell the DM before any replacement.
use super::super::{FormOwner, State};
use super::{
    Draft, Form, GridId, QuickActions, Reason, SectionDraft, SectionForm, SettingsKind, TabId,
    TabKey, TileId, tiles,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::gui::pages::screen) enum Field {
    Name(GridId),
    NewSection(GridId),
    NewQuick(GridId),
    AddSection(GridId, TileId),
    Tab(GridId, TileId, TabId, SettingsKind),
}

impl Field {
    fn durable(&self) -> bool {
        !matches!(self, Self::Name(_))
    }

    pub(super) fn grid(&self) -> &GridId {
        match self {
            Self::Name(grid)
            | Self::NewSection(grid)
            | Self::NewQuick(grid)
            | Self::AddSection(grid, _)
            | Self::Tab(grid, ..) => grid,
        }
    }

    pub(super) fn tab(key: &TabKey, kind: SettingsKind) -> Self {
        Self::Tab(
            key.grid().clone(),
            key.tile().clone(),
            key.tab().clone(),
            kind,
        )
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::gui::pages::screen) enum Value {
    Name(String),
    Section(tiles::section::Settings),
    Quick(Vec<crate::trackers::ActionRef>),
}

/// The setting when opened and the local edit, by the owner of the dialog.
pub(in crate::gui::pages::screen) type Edits = std::collections::BTreeMap<Field, (Value, Value)>;

impl Form {
    fn field(&self) -> &Field {
        match self {
            Self::Rename(open) => &open.field,
            Self::Settings(open) => &open.field,
        }
    }

    fn values(&self) -> Option<(Value, Value)> {
        Some(match self {
            Self::Rename(open) => (
                Value::Name(open.pending.was()?.name.clone()),
                Value::Name(open.pending.draft().clone()),
            ),
            Self::Settings(open) => match &open.draft {
                Draft::NewQuick { pending, .. } => (
                    Value::Quick(Vec::new()),
                    Value::Quick(pending.draft().chosen.as_slice().to_vec()),
                ),
                Draft::QuickActions(pending) => (
                    Value::Quick(pending.settings()?.held().as_slice().to_vec()),
                    Value::Quick(pending.draft().chosen.as_slice().to_vec()),
                ),
                Draft::Section(section, _) => {
                    let initial = match section {
                        SectionDraft::Change(pending) => {
                            tiles::section::Settings::of(pending.settings()?)
                        }
                        _ => tiles::section::Settings::this_session(),
                    };
                    (
                        Value::Section(initial),
                        Value::Section(section.settings().clone()),
                    )
                }
            },
        })
    }
}

impl State {
    fn draft_locations(
        &self,
        campaign: uuid::Uuid,
        screen: &crate::screen::DmScreen,
    ) -> impl Iterator<Item = (&Field, String, Option<&'static str>)> {
        use std::collections::HashMap;
        let loaded = self
            .loaded
            .as_ref()
            .filter(|loaded| loaded.campaign == Some(campaign) && !loaded.edits.is_empty());
        // Use the positions the DM sees now, even after a move. Only the IDs
        // stored in the field can open the editor.
        let mut grids = HashMap::new();
        let mut tiles = HashMap::new();
        let mut tabs = HashMap::new();
        if loaded.is_some()
            && let Ok(screen) = screen.screen()
        {
            for (grid, name) in screen.named_grids() {
                grids.insert(&grid.id, name);
                for (at, tile) in grid.reading_order().into_iter().enumerate() {
                    tiles.insert((&grid.id, &tile.id), at + 1);
                    for (i, tab) in tile.tabs().as_slice().iter().enumerate() {
                        let number = if tile.tabs().has_strip() {
                            Some(i + 1)
                        } else {
                            None
                        };
                        tabs.insert(
                            (&grid.id, &tile.id, tab.id()),
                            (number, SettingsKind::of(tab.kind())),
                        );
                    }
                }
            }
        }
        loaded
            .into_iter()
            .flat_map(|loaded| loaded.edits.keys())
            .filter(|field| field.durable())
            .map(move |field| {
                let grid = field.grid();
                let name = grids.get(grid).unwrap_or(&grid.0);
                let unavailable = if screen.screen().is_err() {
                    Some("Fix DM screen.json to open this draft.")
                } else if !grids.contains_key(grid) {
                    Some("Restore this grid in DM screen.json to open the draft.")
                } else {
                    match field {
                        Field::AddSection(_, tile) | Field::Tab(_, tile, ..)
                            if !tiles.contains_key(&(grid, tile)) =>
                        {
                            Some("Restore this tile in DM screen.json to open the draft.")
                        }
                        Field::Tab(_, tile, tab, kind)
                            if !tabs
                                .get(&(grid, tile, tab))
                                .is_some_and(|(_, now)| *now == Some(*kind)) =>
                        {
                            Some("Restore the original tab in DM screen.json to open the draft.")
                        }
                        _ => None,
                    }
                };
                let tile_name = |tile: &TileId| {
                    tiles.get(&(grid, tile)).map_or_else(
                        || format!("Missing tile {}", tile.0),
                        |number| format!("Tile {number}"),
                    )
                };
                let label = match field {
                    Field::Name(_) => "Grid name".to_owned(),
                    Field::NewSection(_) => "New section tile".to_owned(),
                    Field::NewQuick(_) => "New quick actions tile".to_owned(),
                    Field::AddSection(_, tile) => format!("{} · New section tab", tile_name(tile)),
                    Field::Tab(_, tile, tab, kind) => {
                        let setting = match kind {
                            SettingsKind::Section => "Section settings",
                            SettingsKind::QuickActions => "Quick actions",
                        };
                        let place = tile_name(tile);
                        match tabs.get(&(grid, tile, tab)) {
                            Some((Some(n), _)) => format!("{place} · Tab {n} · {setting}"),
                            Some((None, _)) => format!("{place} · {setting}"),
                            None => format!("{place} · Tab {} · {setting}", tab.as_str()),
                        }
                    }
                };
                (field, format!("DM screen · {name} · {label}"), unavailable)
            })
    }

    pub(crate) fn draft_fields(
        &self,
        campaign: uuid::Uuid,
        screen: &crate::screen::DmScreen,
    ) -> impl Iterator<Item = (String, crate::unsaved::CloseWork)> {
        use crate::unsaved::CloseWork;
        self.draft_locations(campaign, screen)
            .map(move |(field, label, unavailable)| {
                let requested = field.clone();
                let title = label.clone();
                let work = CloseWork::local(
                    "DM screen",
                    splat_content::recovery::key::SCREEN_SETTINGS,
                    format!("{field:?}"),
                    move |root| {
                        if let Some(reason) = unavailable {
                            review(root, campaign, &requested, title.clone(), reason);
                        } else if let Some(loaded) = &mut root.pages.screen.loaded
                            && loaded.campaign == Some(campaign)
                            && loaded.edits.contains_key(&requested)
                        {
                            loaded.resume = Some(requested.clone());
                            root.app.page = crate::Page::Screen;
                        }
                    },
                );
                match unavailable {
                    Some(reason) => (format!("Review {label}"), work.review(reason)),
                    None => (label, work),
                }
            })
    }

    /// Wait until the close prompt or rail menu releases the keyboard, then
    /// reopen the original form through the same checks as its ordinary button.
    pub(in crate::gui::pages::screen) fn open_draft(
        root: &mut crate::gui::SplatRoot,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<crate::gui::SplatRoot>,
    ) {
        use super::{SectionFor, arrange, tabs};
        use crate::gui::pages::screen;
        let Some(loaded) = &mut root.pages.screen.loaded else {
            return;
        };
        let (Some(field), Some(campaign)) = (loaded.resume.take(), loaded.campaign) else {
            return;
        };
        screen::show_grid(root, campaign, field.grid());
        arrange::go(root, crate::screen::Move::Arrange, window, cx);
        let Some(crate::screen::View::Grid(shown)) = screen::view(root) else {
            return;
        };
        match &field {
            _ if &shown.grid.id != field.grid() => {}
            Field::Name(_) => arrange::open_rename(root, shown.grid_key(), false, window, cx),
            Field::NewQuick(_) => super::add_quick(root, &shown.grid_key(), window, cx),
            Field::NewSection(_) => {
                super::choose_section(root, SectionFor::NewTile(&shown.grid_key()), window, cx)
            }
            Field::AddSection(_, tile) => {
                if let Some(key) = shown.tile_key(tile) {
                    super::choose_section(root, SectionFor::Add(&key), window, cx);
                }
            }
            Field::Tab(_, tile, id, kind) => {
                if let Some(key) = shown.tile_key(tile)
                    && let Some(tab) = shown
                        .grid
                        .tile(tile)
                        .and_then(|t| t.tabs().as_slice().iter().find(|tab| tab.id() == id))
                    && SettingsKind::of(tab.kind()) == Some(*kind)
                    && tabs::choose(root, &key.tab_key(tab), window, cx)
                {
                    super::open(
                        root,
                        &key.tab_key(tab),
                        tab.kind().title().to_string(),
                        window,
                        cx,
                    );
                }
            }
        }
        // The file can change after the press but before this frame.
        if root.pages.screen.mode.last().form().is_none() {
            root.pages.screen.arrange.hint = Some(arrange::Hint::Layout(
                "Check DM screen.json, then reopen the draft.".to_owned(),
            ));
        }
    }

    pub(crate) fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        if loaded.campaign != drafts.campaign() {
            return;
        }
        let edits = &mut loaded.edits;
        let (draft, draft_work) = drafts.claim::<Vec<(Field, (Value, Value))>>(
            &loaded.draft_editor,
            splat_content::recovery::Kind::SCREEN_SETTINGS,
        );
        if let Some(saved) = draft_work {
            for (field, edit) in saved {
                edits.entry(field).or_insert(edit);
            }
        }
        let mut saved = edits.iter().filter(|(field, _)| field.durable()).peekable();
        draft.changes(drafts, saved.peek().is_some(), || saved.collect::<Vec<_>>());
    }

    pub(in crate::gui::pages::screen) fn edited(&mut self) {
        let (Some(loaded), Some(form)) = (&mut self.loaded, self.mode.last().form()) else {
            return;
        };
        let Some((before, after)) = form.values() else {
            return;
        };
        let field = form.field();
        if before == after {
            loaded.edits.remove(field);
        } else {
            loaded.edits.insert(field.clone(), (before, after));
        }
    }

    /// Save and explicit cancellation end the same edit. A mode change can hide
    /// the dialog, but only these actions may forget what the DM typed.
    pub(in crate::gui::pages::screen) fn finish_edit(
        &mut self,
        owner: FormOwner,
        ground: &crate::screen::Ground,
        screen: &crate::screen::DmScreen,
    ) {
        let mode = self.mode.at(ground, screen);
        if owner.current(mode).is_some()
            && let Some(form) = mode.close()
            && let Some(loaded) = &mut self.loaded
        {
            loaded.edits.remove(form.field());
        }
    }

    pub(in crate::gui::pages::screen) fn resume(&mut self, form: &mut Form) {
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        let field = form.field();
        let Some((before, after)) = loaded.edits.get(field) else {
            return;
        };
        let Some((now, _)) = form.values() else {
            return;
        };
        if after == &now {
            loaded.edits.remove(field);
            return;
        }
        let changed = (before != &now).then_some(Reason::Changed);
        match (form, after) {
            (Form::Rename(open), Value::Name(name)) => {
                *open.pending.draft_mut() = name.clone();
                open.refused = changed;
            }
            (Form::Settings(open), value) => {
                match (&mut open.draft, value) {
                    (Draft::NewQuick { pending, .. }, Value::Quick(actions)) => {
                        pending.draft_mut().chosen =
                            QuickActions::from_list(actions.clone()).held().clone();
                    }
                    (Draft::QuickActions(pending), Value::Quick(actions)) => {
                        // The file still owns the entries past nine.
                        pending.draft_mut().chosen =
                            QuickActions::from_list(actions.clone()).held().clone();
                    }
                    (Draft::Section(section, form), Value::Section(settings)) => {
                        *section.settings_mut() = settings.clone();
                        *form = SectionForm::Settings;
                    }
                    _ => return,
                }
                open.refused = changed;
            }
            _ => {}
        }
    }
}

fn review(
    root: &mut crate::gui::SplatRoot,
    campaign: uuid::Uuid,
    field: &Field,
    label: String,
    reason: &str,
) {
    let Some(edit) = root
        .pages
        .screen
        .loaded
        .as_ref()
        .filter(|loaded| loaded.campaign == Some(campaign))
        .and_then(|loaded| loaded.edits.get(field))
        .cloned()
    else {
        return;
    };
    let words = match &edit.1 {
        Value::Name(name) => name.clone(),
        Value::Section(section) => section.draft_words(),
        Value::Quick(actions) => actions
            .iter()
            .map(|action| format!("{} · {}", action.tracker, action.words()))
            .collect::<Vec<_>>()
            .join("\n"),
    };
    let field = field.clone();
    let id = crate::gui::DraftId::Screen(format!("{field:?}"));
    root.review_draft(id, label, reason.to_owned(), words, move |root| {
        // Only an edit that still has no editor can be discarded here.
        let screen = &mut root.pages.screen;
        if !screen
            .draft_locations(campaign, &root.app.screen)
            .any(|(key, _, reason)| key == &field && reason.is_some())
        {
            return None;
        }
        let edits = &mut screen.loaded.as_mut()?.edits;
        if edits.get(&field) != Some(&edit) {
            return None;
        }
        let removed = edits.remove(&field)?;
        let restore = field.clone();
        let owner = field.clone();
        Some(crate::gui::DiscardedDraft::new(
            move |_, pages| {
                pages.screen.loaded.as_ref().is_some_and(|loaded| {
                    loaded.campaign == Some(campaign) && !loaded.edits.contains_key(&owner)
                })
            },
            move |_, pages| {
                let Some(loaded) = pages.screen.loaded.as_mut() else {
                    return false;
                };
                loaded.edits.insert(restore.clone(), removed.clone());
                true
            },
        ))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_settings_name_the_grid_tile_and_tab_to_resume() {
        use crate::fixtures::Seed;
        use crate::gui::harness::Shell;
        use crate::screen::{Section, Target};
        let name = "saved-screen-settings";
        let mut shell = Shell::small(name, Seed::Campaign);
        shell.click("DM screen");
        // Two grids have the same name. The second tile in the file is first on screen.
        let original = br#"{"version":2,"grids":[
        {"id":"table","name":"Table","tiles":[
            {"id":"right","col":6,"row":0,"cols":6,"rows":5,"tabs":[
                {"id":"first","kind":"section","heading":"Recap"},
                {"id":"second","kind":"section","heading":"Log"}]},
            {"id":"left","col":0,"row":0,"cols":6,"rows":5,"tabs":[
                {"id":"keys","kind":"quick-actions"}]}]},
        {"id":"other","name":"Table","tiles":[]}
    ]}"#;
        shell.outside_change(original);
        shell.update_and_notify(|root| {
            let grid = &root.app.screen.screen().unwrap().grids()[0];
            let edits = &mut root.pages.screen.loaded.as_mut().unwrap().edits;
            let section = |heading: &str| {
                Value::Section(tiles::section::Settings::of(&Section {
                    target: Target::ThisSession,
                    heading: heading.to_owned(),
                }))
            };
            for tile in grid.tiles() {
                for tab in tile.tabs().as_slice() {
                    let kind = SettingsKind::of(tab.kind()).unwrap();
                    let key = Field::Tab(grid.id.clone(), tile.id.clone(), tab.id().clone(), kind);
                    let edit = match tab.kind() {
                    crate::screen::Kind::Section(old) => {
                        (section(&old.heading), section(&format!("{} draft", old.heading)))
                    }
                    crate::screen::Kind::QuickActions(_) => (
                        Value::Quick(Vec::new()),
                        Value::Quick(serde_json::from_str(
                            r#"[{"tracker":"race_clock","label":"Enter room","does":{"add":10}}]"#,
                        ).unwrap()),
                    ),
                    _ => unreachable!(),
                };
                    edits.insert(key, edit);
                }
            }
            edits.insert(
                Field::NewSection(grid.id.clone()),
                (section(""), section("A new tile")),
            );
            edits.insert(
                Field::AddSection(grid.id.clone(), grid.tiles()[0].id.clone()),
                (section(""), section("A new tab")),
            );
        });
        let mut shell = shell.reopen(name);
        shell.expect_index();
        shell.click("Drafts saved locally");
        for entry in [
            "New section tile",
            "Tile 1 · Quick actions",
            "Tile 2 · New section tab",
            "Tile 2 · Tab 1 · Section settings",
            "Tile 2 · Tab 2 · Section settings",
        ] {
            shell.expect_unclipped(&format!("DM screen · 1 · Table · {entry}"));
        }
        shell.capture("screen-draft-menu__settings__960x640");
        // A different editor enters above the active row. Its position changes,
        // but the keyboard must still be on the second section.
        let log = "DM screen · 1 · Table · Tile 2 · Tab 2 · Section settings";
        shell.press("end");
        shell.update_and_notify(|root| {
            root.app.sessions.gv_new_template();
            root.app.sessions.gv_set_new_template_name("Camp");
        });
        shell.expect_unclipped("Resume Template draft");
        let focused = |shell: &mut Shell, name: &str| {
            let row = shell.expect_unclipped(name);
            crate::gui::kit::probe::focused()
                .is_some_and(|(focus, _)| row.contains(&focus.center()))
        };
        assert!(
            focused(&mut shell, log),
            "the active draft follows its owner"
        );
        shell.update_and_notify(|root| root.app.sessions.gv_cancel_new_template());

        // Sync removed the active tab and the left tile, and changed the
        // first tab to another kind. Only the two Add forms can still open.
        shell.outside_change(
            br#"{"version":2,"grids":[
            {"id":"table","name":"Table","tiles":[
                {"id":"right","col":6,"row":0,"cols":6,"rows":5,"tabs":[
                    {"id":"first","kind":"quick-actions"}]}]},
            {"id":"other","name":"Table","tiles":[]}
        ]}"#,
        );
        shell.settle();
        shell.expect_no_target(
            "DM screen · 1 · Table · New section tile",
            "removing the focused tab closes the menu",
        );
        let trigger = "id:rail-saved-drafts-trigger";
        shell.click(trigger);
        assert!(shell.shows_text("Restore this tile in DM screen.json to open the draft."));
        assert!(shell.shows_text("Restore the original tab in DM screen.json to open the draft."));
        shell.press("end");
        let last = "Review DM screen · 1 · Table · Tile 1 · Tab second · Section settings";
        assert!(focused(&mut shell, last), "End reaches a read-only review");
        shell.press("up enter");
        shell.click("Copy draft");
        assert_eq!(
            shell.clipboard_text().as_deref(),
            Some("Recap draft"),
            "the changed tab keeps its heading"
        );
        shell.click_through(&["Discard draft", "id:close-draft-review", trigger]);
        shell.expect_no_target(
            "Review DM screen · 1 · Table · Tile 1 · Section settings",
            "discard only the reviewed tab",
        );
        shell.press("escape");
        shell
            .outside_change(br#"{"version":2,"grids":[{"id":"other","name":"Table","tiles":[]}]}"#);
        shell.click(trigger);
        assert!(shell.shows_text("Restore this grid in DM screen.json to open the draft."));
        shell.press("escape");

        // The original field still owns its words when the grid returns.
        shell.outside_change(original);
        shell.click_through(&[trigger, log]);
        shell.click("id:screen-section-heading");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some("Log draft"));
    }
}
