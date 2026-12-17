//! Keep only edits. A new dialog always gets its own hold of the current target. If the
//! setting changed while away, let the usual refusal tell the DM before any replacement.
use super::super::{FormOwner, State};
use super::{
    Draft, Form, GridId, QuickActions, Reason, SectionDraft, SectionForm, SettingsKind, TabId,
    TabKey, TileId, tiles,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::gui::pages::screen) enum Field {
    Name(GridId),
    NewSection(GridId),
    NewQuick(GridId),
    AddSection(GridId, TileId),
    Tab(GridId, TileId, TabId, SettingsKind),
}

impl Field {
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

#[derive(PartialEq, Serialize, Deserialize)]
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
                    Value::Quick(pending.was()?.held().as_slice().to_vec()),
                    Value::Quick(pending.draft().chosen.as_slice().to_vec()),
                ),
                Draft::Section(section, _) => {
                    let initial = match section {
                        SectionDraft::Change(pending) => {
                            tiles::section::Settings::of(pending.was()?)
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
    pub(crate) fn draft_fields(
        &self,
        campaign: uuid::Uuid,
    ) -> impl Iterator<Item = (&GridId, &'static str, crate::unsaved::CloseWork)> {
        use crate::unsaved::CloseWork;
        self.loaded
            .as_ref()
            .filter(|loaded| loaded.campaign == Some(campaign))
            .into_iter()
            .flat_map(|loaded| loaded.edits.keys())
            .map(move |field| {
                let label = match field {
                    Field::Name(_) => "Grid name",
                    Field::NewSection(_)
                    | Field::AddSection(..)
                    | Field::Tab(.., SettingsKind::Section) => "Section settings",
                    Field::NewQuick(_) | Field::Tab(.., SettingsKind::QuickActions) => {
                        "Quick actions"
                    }
                };
                let requested = field.clone();
                let work = CloseWork::local(
                    "DM screen",
                    splat_content::recovery::key::SCREEN_SETTINGS,
                    move |root| {
                        if let Some(loaded) = &mut root.pages.screen.loaded
                            && loaded.campaign == Some(campaign)
                            && loaded.edits.contains_key(&requested)
                        {
                            loaded.resume = Some(requested.clone());
                            root.app.page = crate::Page::Screen;
                        }
                    },
                );
                (field.grid(), label, work)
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
        if &shown.grid.id != field.grid() {
            return;
        }
        match &field {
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
        draft.changes(drafts, !edits.is_empty(), || {
            edits.iter().collect::<Vec<_>>()
        });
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
