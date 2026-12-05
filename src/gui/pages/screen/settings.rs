//! A tile's settings: the contract's hook for a kind that has some (a section tile's note and
//! heading, a quick-action tile's actions). `Settings` in Arrange mode, or `Add tile` for a kind
//! with settings, opens a dialog with the kind's own form (`tiles::settings_form`). The draft
//! holds its tile as it was (`DmScreen::pending`); `Save` commits it (`DmScreen::commit_pending`),
//! which writes only while the tile is as held, so the result and its Undo are the page's. When
//! the tile changed since (a sync), the dialog stays open and says so, with `Keep editing` (the
//! hold now holds the tile as it is, so a second Save replaces those settings) and `Discard`;
//! when the tile is gone, only `Discard`. `Cancel` and Escape write nothing. The form is small,
//! so its words stay unsaved until its own `Save` (AGENTS.md, Saved work stays saved). The
//! dialog is Arrange mode's (`super::Form`): when Arrange ends, it goes with its words.
use super::{Form, arrange, tiles};
use crate::gui::theme::{Type, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{Kind, QuickActions, Reason, Section, SettingsDraft, TabKey, Why};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window, div};
use std::rc::Rc;

/// The settings dialog open, as the mode holds it now (for drawing).
fn shown(root: &SplatRoot) -> Option<&Open> {
    match root.pages.screen.mode.last().form()? {
        Form::Settings(open) => Some(open),
        Form::Rename(_) => None,
    }
}

#[derive(Clone, Copy)]
pub(super) enum SettingsKind {
    Section,
    QuickActions,
}

impl SettingsKind {
    pub(super) fn of(kind: &Kind) -> Option<Self> {
        match kind {
            Kind::Section(_) => Some(Self::Section),
            Kind::QuickActions(_) => Some(Self::QuickActions),
            _ => None,
        }
    }
}

enum Draft {
    Section(SettingsDraft<Section, tiles::section::Settings>),
    QuickActions(SettingsDraft<QuickActions, tiles::quick::Draft>),
}

pub(super) enum DraftRef<'a> {
    Section(&'a tiles::section::Settings),
    QuickActions(&'a tiles::quick::Draft),
}

pub(super) enum DraftMut<'a> {
    Section(&'a mut tiles::section::Settings),
    QuickActions(&'a mut tiles::quick::Draft),
}

impl Draft {
    fn target(&self) -> Option<&TabKey> {
        match self {
            Self::Section(draft) => draft.target().map(|key| key.tab()),
            Self::QuickActions(draft) => draft.target().map(|key| key.tab()),
        }
    }

    fn waits(&self) -> Option<&'static str> {
        match self {
            Self::Section(draft) => draft.draft().settings().err(),
            Self::QuickActions(_) => None,
        }
    }

    fn save(
        &mut self,
        screen: &mut crate::screen::DmScreen,
    ) -> Option<Result<crate::screen::Committed, Reason>> {
        match self {
            Self::Section(draft) => {
                let settings = draft.draft().settings().ok()?;
                Some(screen.commit_pending(draft, settings))
            }
            Self::QuickActions(draft) => {
                let settings = draft.draft().settings();
                Some(screen.commit_pending(draft, settings))
            }
        }
    }
}

pub(super) fn draft(root: &SplatRoot) -> Option<DraftRef<'_>> {
    Some(match &shown(root)?.draft {
        Draft::Section(draft) => DraftRef::Section(draft.draft()),
        Draft::QuickActions(draft) => DraftRef::QuickActions(draft.draft()),
    })
}

fn draft_mut<'r>(
    root: &'r mut SplatRoot,
    owner: &Rc<()>,
    window: &Window,
    cx: &gpui::App,
) -> Option<DraftMut<'r>> {
    let Form::Settings(open) = super::mode(root, window, cx).form_mut()? else {
        return None;
    };
    if !Rc::ptr_eq(owner, &open.owner) {
        return None;
    }
    open.refused = None;
    Some(match &mut open.draft {
        Draft::Section(draft) => DraftMut::Section(draft.draft_mut()),
        Draft::QuickActions(draft) => DraftMut::QuickActions(draft.draft_mut()),
    })
}

/// The one way a kind's settings form gets a handler: `change` takes the draft of the settings
/// dialog open at the event (`draft_mut`), and nothing else of the app; with no dialog open
/// (Arrange ended, or waits for its file) nothing changes. Then the window draws again.
pub(super) fn on_draft<E: ?Sized + 'static>(
    root: &SplatRoot,
    cx: &Context<SplatRoot>,
    change: impl Fn(DraftMut<'_>, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    let owner = shown(root).expect("the form's draft").owner.clone();
    cx.listener(move |root, event: &E, window, cx| {
        if let Some(draft) = draft_mut(root, &owner, window, cx) {
            change(draft, event);
        }
        cx.notify();
    })
}

/// A settings dialog that is open: the draft with its hold, and why its last Save was refused,
/// while that is said.
pub(crate) struct Open {
    title: String,
    owner: Rc<()>,
    draft: Draft,
    refused: Option<Reason>,
}

impl Open {
    pub(super) fn target(&self) -> Option<&TabKey> {
        self.draft.target()
    }

    /// The file reads again: a refusal for a file that could not be read ends with that fault.
    pub(super) fn read_again(&mut self) {
        if self.refused == Some(Reason::Unreadable) {
            self.refused = None;
        }
    }
}

/// Open the settings of the tile `key` names, in Arrange mode: true when its kind has any.
pub(super) fn open(
    root: &mut SplatRoot,
    key: &TabKey,
    title: String,
    window: &Window,
    cx: &gpui::App,
) -> bool {
    if !arrange::acts_on(root, window, cx, key.grid())
        || super::current_tab(root, key.tile_key()).as_ref() != Some(key)
    {
        return false;
    }
    let screen = &root.app.screen;
    let Some(kind) = screen.tab(key).and_then(|tab| SettingsKind::of(tab.kind())) else {
        return false;
    };
    let draft = match kind {
        SettingsKind::Section => screen
            .tab_settings(key.clone(), tiles::section::Settings::of)
            .map(Draft::Section),
        SettingsKind::QuickActions => screen
            .tab_settings(key.clone(), tiles::quick::Draft::of)
            .map(Draft::QuickActions),
    };
    let Some(draft) = draft else {
        return false;
    };
    super::mode(root, window, cx).open(Form::Settings(Open {
        title,
        owner: Rc::new(()),
        draft,
        refused: None,
    }))
}

/// Why a dialog's commit was refused, in its words; `thing` names its target (`tile`, `grid`).
pub(super) fn refusal(reason: &Reason, thing: &str) -> kit::Message {
    let (tone, words) = match reason {
        Reason::Gone => (
            kit::Tone::Warning,
            format!("This {thing} is no longer in DM screen.json."),
        ),
        Reason::Changed => (
            kit::Tone::Warning,
            format!("This {thing} changed in DM screen.json since you opened it."),
        ),
        Reason::Rule(Why::BlankName) => (kit::Tone::Error, "Give it a name.".to_owned()),
        Reason::Rule(_) => (
            kit::Tone::Error,
            "Not saved. This change does not fit the grid.".to_owned(),
        ),
        Reason::Unreadable => (
            kit::Tone::Error,
            "Not saved. Splat cannot read DM screen.json.".to_owned(),
        ),
        Reason::ChangedOutside | Reason::NotSaved(_) => (
            kit::Tone::Error,
            "Not saved. The page’s footer says why.".to_owned(),
        ),
    };
    kit::Message::new(tone, words)
}

/// The settings dialog, while one is open.
pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let open = shown(root)?;
    let title = format!("{} settings", open.title);
    let waits = open.draft.waits();
    let refused = open.refused.clone();
    let owner = open.owner.clone();
    let form = tiles::settings_form(root, window, cx)?;
    let entity = cx.entity().downgrade();
    let c = colors();
    let mut dialog = kit::Dialog::new("screen-settings", title).child(form);
    if let Some(reason) = waits {
        dialog = dialog.child(div().child(kit::text(Type::Small, c.muted, reason)));
    }
    let discard = || {
        kit::Button::destructive("screen-settings-discard", "Discard")
            .density(crate::gui::theme::Density::Read)
            .on_click(cx.listener(|root, _, window, cx| {
                arrange::close(root, window, cx);
            }))
    };
    // A refusal's choices are the message's (`kit::Message`): they start at its text, the safe
    // one first, then `L` before `Discard`.
    match &refused {
        Some(reason @ Reason::Changed) => {
            let keep = kit::Button::secondary("screen-settings-keep", "Keep editing")
                .density(crate::gui::theme::Density::Read)
                .on_click(cx.listener(|root, _, window, cx| {
                    if let Some(Form::Settings(open)) = super::mode(root, window, cx).form_mut() {
                        open.refused = None;
                    }
                    cx.notify();
                }));
            dialog = dialog.child(
                refusal(reason, "tile")
                    .actions_under()
                    .action(keep)
                    .destructive(discard()),
            );
        }
        Some(reason @ Reason::Gone) => {
            dialog = dialog.child(
                refusal(reason, "tile")
                    .actions_under()
                    .destructive(discard()),
            );
        }
        other => {
            if let Some(reason) = other {
                dialog = dialog.child(refusal(reason, "tile"));
            }
            dialog = dialog
                .action(
                    kit::Button::secondary("screen-settings-cancel", "Cancel").on_click(
                        cx.listener(|root, _, window, cx| {
                            arrange::close(root, window, cx);
                        }),
                    ),
                )
                .action(
                    kit::Button::primary("screen-settings-save", "Save")
                        .blocked(waits)
                        .on_click(cx.listener({
                            let owner = owner.clone();
                            move |root, _, window, cx| save(root, &owner, window, cx)
                        })),
                );
        }
    }
    Some(
        dialog
            .on_escape(move |window, cx| {
                let _ = entity.update(cx, |root, cx| arrange::close(root, window, cx));
            })
            .into_any_element(),
    )
}

/// Commit the draft: the dialog closes when it was written (or changed nothing), and stays open
/// with why when it was refused. With Arrange ended there is no dialog and nothing to write.
fn save(root: &mut SplatRoot, owner: &Rc<()>, window: &Window, cx: &mut Context<SplatRoot>) {
    let ground = super::ground(root, window, cx);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    let Some(Form::Settings(open)) = mode.form_mut() else {
        return;
    };
    if !Rc::ptr_eq(owner, &open.owner) {
        return;
    }
    let Some(result) = open.draft.save(&mut root.app.screen) else {
        return;
    };
    match result {
        Ok(_) => {
            mode.close();
        }
        Err(reason) => open.refused = Some(reason),
    }
    cx.notify();
}
