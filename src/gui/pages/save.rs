//! The visible form that has the keyboard. A field, a checkbox and a button inside
//! a form all name the same owner. Navigation can fall back to one pending form,
//! never the first form to pass validation.
use super::SplatRoot;
use gpui::{App, KeyContext, SharedString, Window};

const OWNER: &str = "save-form";

pub(super) fn scope(id: impl Into<SharedString>) -> KeyContext {
    let mut context = KeyContext::default();
    context.add("SaveForm");
    context.set(OWNER, id.into());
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

    pub(super) fn form(&self) -> Option<&str> {
        match self {
            Self::Form(name) => Some(name.as_ref()),
            Self::Navigation | Self::Panel | Self::SessionNote => None,
        }
    }

    /// The focused form, even when unchanged or blocked. With focus elsewhere,
    /// only a single visible pending form can own the key.
    pub(super) fn owner<'a, T>(
        &self,
        forms: impl IntoIterator<Item = (T, bool, &'a str)>,
    ) -> Option<T> {
        match self {
            Self::Panel | Self::SessionNote => None,
            Self::Form(name) => forms
                .into_iter()
                .find_map(|(form, _, id)| (id == name.as_ref()).then_some(form)),
            Self::Navigation => {
                let mut pending = forms
                    .into_iter()
                    .filter_map(|(form, changed, _)| changed.then_some(form));
                let first = pending.next()?;
                pending.next().is_none().then_some(first)
            }
        }
    }
}
