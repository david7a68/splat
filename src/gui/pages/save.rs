//! The visible form that has the keyboard. A field, a checkbox and a button inside
//! a form all name the same owner. Navigation can fall back to one pending form,
//! never the first form to pass validation.
use super::SplatRoot;
use gpui::{App, KeyContext, SharedString, Window};

const OWNER: &str = "save-form";

/// The target itself supplies the GPUI key. A candidate cannot advertise
/// one form's name and then dispatch another form's Save.
pub(super) trait Form {
    fn key(&self) -> SharedString;
}

impl Form for crate::SettingsForm {
    fn key(&self) -> SharedString {
        self.id().into()
    }
}

impl Form for splat_encounters_ui::encounters::model::SaveTarget {
    fn key(&self) -> SharedString {
        match self {
            Self::Encounter => "encounter",
            Self::Creature => "creature",
            Self::Group => "group",
        }
        .into()
    }
}

pub(super) enum Single {
    Account,
    Session,
    NewEntry,
}

impl Form for Single {
    fn key(&self) -> SharedString {
        match self {
            Self::Account => "account",
            Self::Session => "SessionForm",
            Self::NewEntry => "NewLibraryEntry",
        }
        .into()
    }
}

pub(super) fn scope(form: impl Form) -> KeyContext {
    let mut context = KeyContext::default();
    context.add("SaveForm");
    context.set(OWNER, form.key());
    context
}

#[derive(Default)]
pub(crate) enum Focus {
    #[default]
    Navigation,
    Form(SharedString),
    SessionNote,
    Panel,
}

impl Focus {
    pub(crate) fn read(root: &SplatRoot, window: &Window, cx: &App) -> Self {
        if window.focused(cx).is_none() || root.focus.is_focused(window) {
            // While the page area takes typed words for Notes, the panel's
            // editor shows its focus ring and owns Save as well.
            return if super::sessions::note::page_text(root).is_some() {
                Self::SessionNote
            } else {
                Self::Navigation
            };
        }
        let stack = window.context_stack();
        if stack.iter().any(|context| context.contains("SessionNote")) {
            return Self::SessionNote;
        }
        if super::lookup::has_keyboard(root, window, cx)
            || stack.iter().any(|context| context.contains("NotesPanel"))
        {
            return Self::Panel;
        }
        stack
            .iter()
            .rev()
            .find_map(|context| context.get(OWNER).cloned())
            .map_or(Self::Navigation, Self::Form)
    }

    pub(crate) fn on_page(&self) -> bool {
        !matches!(self, Self::Panel | Self::SessionNote)
    }

    pub(super) fn in_form(&self, form: impl Form) -> bool {
        matches!(self, Self::Form(name) if *name == form.key())
    }

    /// The focused form, even when unchanged or blocked. With focus elsewhere,
    /// only a single visible pending form can own the key.
    pub(super) fn owner<T: Form>(&self, forms: impl IntoIterator<Item = (T, bool)>) -> Option<T> {
        match self {
            Self::Panel | Self::SessionNote => None,
            Self::Form(name) => forms
                .into_iter()
                .find_map(|(form, _)| (form.key() == *name).then_some(form)),
            Self::Navigation => {
                let mut pending = forms
                    .into_iter()
                    .filter_map(|(form, changed)| changed.then_some(form));
                let first = pending.next()?;
                pending.next().is_none().then_some(first)
            }
        }
    }
}
