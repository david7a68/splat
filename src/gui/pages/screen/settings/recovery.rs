//! Keep only edits. A new dialog always gets its own hold of the current target. If the
//! setting changed while away, let the usual refusal tell the DM before any replacement.
use super::super::State;
use super::{
    Draft, Form, GridId, QuickActions, Reason, SectionDraft, SectionForm, SettingsKind, TabId,
    TabKey, TileId, tiles,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::gui::pages::screen) enum Field {
    Name(GridId),
    NewSection(GridId),
    AddSection(GridId, TileId),
    Tab(GridId, TileId, TabId, SettingsKind),
}

impl Field {
    pub(super) fn grid(&self) -> &GridId {
        match self {
            Self::Name(grid)
            | Self::NewSection(grid)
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
    fn field(&self) -> Option<&Field> {
        match self {
            Self::Rename(open) => Some(&open.field),
            Self::Settings(open) => Some(&open.field),
            Self::Due(_) => None,
        }
    }

    fn values(&self) -> Option<(Value, Value)> {
        Some(match self {
            Self::Due(_) => return None,
            Self::Rename(open) => (
                Value::Name(open.pending.was()?.name.clone()),
                Value::Name(open.pending.draft().clone()),
            ),
            Self::Settings(open) => match &open.draft {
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
    pub(crate) fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        const KEY: &str = "screen-settings";
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        if loaded.campaign != drafts.campaign() {
            return;
        }
        let edits = &mut loaded.edits;
        if let Some(saved) = drafts.restore::<Vec<(Field, (Value, Value))>>(KEY) {
            for (field, edit) in saved {
                edits.entry(field).or_insert(edit);
            }
        }
        drafts.keep(
            KEY,
            (!edits.is_empty()).then(|| edits.iter().collect::<Vec<_>>()),
        );
    }

    pub(in crate::gui::pages::screen) fn edited(&mut self) {
        let (Some(loaded), Some(form)) = (&mut self.loaded, self.mode.last().form()) else {
            return;
        };
        let (Some(field), Some((before, after))) = (form.field(), form.values()) else {
            return;
        };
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
        ground: &crate::screen::Ground,
        screen: &crate::screen::DmScreen,
    ) {
        if let Some(form) = self.mode.at(ground, screen).close()
            && let Some(field) = form.field()
            && let Some(loaded) = &mut self.loaded
        {
            loaded.edits.remove(field);
        }
    }

    pub(in crate::gui::pages::screen) fn resume(&mut self, form: &mut Form) {
        let (Some(loaded), Some(field)) = (&mut self.loaded, form.field()) else {
            return;
        };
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
