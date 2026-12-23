//! Which form Ctrl+S saves: the one that has the keyboard, in any of its controls.
use super::SplatRoot;
use gpui::{App, KeyContext, SharedString, Window};

const OWNER: &str = "save-form";

pub(super) trait Form {
    fn key(&self) -> SharedString;
}

impl Form for crate::SettingsForm {
    fn key(&self) -> SharedString {
        self.id().into()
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
            // The page area can take typed words for the session note.
            return if super::sessions::note::page_text(root, window).is_some() {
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

    /// The form with the keyboard, also when it cannot save. With the keyboard on no form, the one
    /// form that changed, if it is the only one.
    pub(super) fn owner<T: Form>(&self, forms: impl IntoIterator<Item = (T, bool)>) -> Option<T> {
        match self {
            Self::Panel | Self::SessionNote => None,
            Self::Form(name) => {
                let mut forms = forms.into_iter().map(|(form, _)| form);
                forms.find(|form| form.key() == *name)
            }
            Self::Navigation => {
                let mut changed = forms.into_iter().filter(|(_, changed)| *changed);
                let (form, _) = changed.next()?;
                changed.next().is_none().then_some(form)
            }
        }
    }
}
