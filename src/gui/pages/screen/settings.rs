//! A tile's settings: the contract's hook for a kind that has some (a section tile's note and
//! heading, a quick-action tile's actions). `Settings` in Arrange mode, or `Add tile` for a kind
//! with settings, opens a dialog with the kind's own form (`tiles::settings_form`). The draft
//! holds its tile as it was (`DmScreen::pending`); `Save` commits it (`DmScreen::commit_pending`),
//! which writes only while the tile is as held, so the result and its Undo are the page's. When
//! the tile changed since (a sync), the dialog stays open and says so, with `Keep editing` (the
//! hold now holds the tile as it is, so a second Save replaces those settings) and `Discard`;
//! when the tile is gone, only `Discard`. Escape preserves a refused edit. An
//! interruption keeps it for the next time this same form opens. Only Save changes the file.
use super::{Form, FormOwner, arrange, tabs, tile, tiles};
use crate::gui::theme::{Density, Type, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{
    GridId, GridKey, Kind, OnGrid, OnTile, Pending, QuickActions, Reason, Section, SettingsDraft,
    TabId, TabKey, Tile, TileId, TileKey, Why,
};
use gpui::prelude::*;
use gpui::{AnyElement, Context, FocusHandle, IntoElement, ParentElement, Styled, Window, div};

mod recovery;
pub(super) use recovery::{Edits, Field};

/// The settings dialog open, as the mode holds it now (for drawing).
fn shown(root: &SplatRoot) -> Option<&Open> {
    match root.pages.screen.mode.last().form()? {
        Form::Settings(open) => Some(open),
        Form::Rename(_) => None,
    }
}

#[derive(
    Clone, Copy, Debug, PartialOrd, Ord, Eq, PartialEq, serde::Serialize, serde::Deserialize,
)]
pub(super) enum SettingsKind {
    Section,
    QuickActions,
}

impl SettingsKind {
    pub(super) fn action(self) -> &'static str {
        match self {
            Self::Section => "Change section…",
            Self::QuickActions => "Change actions…",
        }
    }

    pub(super) fn of(kind: &Kind) -> Option<Self> {
        match kind {
            Kind::Section(_) => Some(Self::Section),
            Kind::QuickActions(_) => Some(Self::QuickActions),
            _ => None,
        }
    }
}

enum Draft {
    Section(SectionDraft, SectionForm),
    QuickActions(SettingsDraft<QuickActions, tiles::quick::Draft>),
    NewQuick {
        pending: Pending<GridKey, tiles::quick::Draft>,
        id: TileId,
    },
}

enum SectionDraft {
    NewTile {
        pending: Pending<GridKey, tiles::section::Settings>,
        id: TileId,
    },
    Add {
        pending: Pending<TileKey, tiles::section::Settings>,
        previous: Option<TabId>,
    },
    Change(SettingsDraft<Section, tiles::section::Settings>),
}

enum SectionForm {
    Headings(kit::KeyList),
    Picking(kit::KeyList),
    Settings,
}

impl SectionDraft {
    fn settings(&self) -> &tiles::section::Settings {
        match self {
            Self::NewTile { pending, .. } => pending.draft(),
            Self::Add { pending, .. } => pending.draft(),
            Self::Change(pending) => pending.draft(),
        }
    }

    fn settings_mut(&mut self) -> &mut tiles::section::Settings {
        match self {
            Self::NewTile { pending, .. } => pending.draft_mut(),
            Self::Add { pending, .. } => pending.draft_mut(),
            Self::Change(pending) => pending.draft_mut(),
        }
    }

    fn save(
        &mut self,
        screen: &mut crate::screen::DmScreen,
        section: Section,
    ) -> Option<Result<crate::screen::Committed, Reason>> {
        Some(match self {
            Self::NewTile { pending, id } => {
                let kind = Kind::Section(section);
                let place = pending.was()?.first_free(kind.spec().default);
                screen.commit_pending(pending, OnGrid::AddTile(Tile::new(id.clone(), place, kind)))
            }
            Self::Add { pending, previous } => screen.commit_pending(
                pending,
                OnTile::add_tab(Kind::Section(section), previous.clone()),
            ),
            Self::Change(pending) => screen.commit_pending(pending, section),
        })
    }
}

pub(super) enum DraftRef<'a> {
    Section(&'a tiles::section::Settings),
    QuickActions(&'a tiles::quick::Draft),
}

pub(super) enum DraftMut<'a> {
    Section(&'a mut tiles::section::Settings),
    QuickActions(&'a mut tiles::quick::Draft),
}

/// Check against the note as it is now, both when drawing Save and on each press.
fn section(root: &mut SplatRoot, picked: Option<&str>) -> Option<Result<Section, &'static str>> {
    let DraftRef::Section(settings) = draft(root)? else {
        return None;
    };
    Some(settings.clone().for_heading(root, picked))
}

pub(super) fn draft(root: &SplatRoot) -> Option<DraftRef<'_>> {
    Some(match &shown(root)?.draft {
        Draft::Section(draft, _) => DraftRef::Section(draft.settings()),
        Draft::QuickActions(draft) => DraftRef::QuickActions(draft.draft()),
        Draft::NewQuick { pending, .. } => DraftRef::QuickActions(pending.draft()),
    })
}

fn draft_mut<'r>(
    root: &'r mut SplatRoot,
    owner: FormOwner,
    window: &Window,
    cx: &gpui::App,
) -> Option<DraftMut<'r>> {
    let open = current(root, owner, window, cx)?;
    if matches!(open.refused, Some(Reason::Changed | Reason::Gone)) {
        return None;
    }
    open.refused = None;
    Some(match &mut open.draft {
        Draft::Section(draft, _) => DraftMut::Section(draft.settings_mut()),
        Draft::QuickActions(draft) => DraftMut::QuickActions(draft.draft_mut()),
        Draft::NewQuick { pending, .. } => DraftMut::QuickActions(pending.draft_mut()),
    })
}

fn current<'r>(
    root: &'r mut SplatRoot,
    owner: FormOwner,
    window: &Window,
    cx: &gpui::App,
) -> Option<&'r mut Open> {
    if root.app.page != crate::Page::Screen {
        return None;
    }
    let Form::Settings(open) = owner.current(super::mode(root, window, cx))? else {
        return None;
    };
    Some(open)
}

/// The one way a kind's settings form gets a handler: `change` takes the draft of the settings
/// dialog open at the event (`draft_mut`), and nothing else of the app; with no dialog open
/// (Arrange ended, or waits for its file) nothing changes. Then the window draws again.
pub(super) fn on_draft<E: ?Sized + 'static>(
    root: &SplatRoot,
    cx: &Context<SplatRoot>,
    change: impl Fn(DraftMut<'_>, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    let owner = shown(root).expect("the open draft").owner;
    cx.listener(move |root, event: &E, window, cx| {
        if let Some(draft) = draft_mut(root, owner, window, cx) {
            change(draft, event);
            root.pages.screen.edited();
        }
        cx.notify();
    })
}

/// A settings dialog that is open: the draft with its hold, and why its last Save was refused,
/// while that is said.
pub(crate) struct Open {
    title: String,
    field: Field,
    pub(super) owner: FormOwner,
    draft: Draft,
    pub(super) refused: Option<Reason>,
}

impl Open {
    /// A heading press belongs to one showing of the picker, even in the same draft.
    fn show_section(&mut self, next: SectionForm) {
        if let Draft::Section(_, form) = &mut self.draft {
            *form = next;
            self.owner = FormOwner::new();
        }
    }

    pub(super) fn grid(&self) -> &GridId {
        self.field.grid()
    }

    pub(super) fn opens_in_play(&self) -> bool {
        matches!(
            self.draft,
            Draft::Section(SectionDraft::Add { .. } | SectionDraft::Change(_), _)
                | Draft::QuickActions(_)
        )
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
            .map(|draft| Draft::Section(SectionDraft::Change(draft), SectionForm::Settings)),
        SettingsKind::QuickActions => screen
            .tab_settings(key.clone(), tiles::quick::Draft::of)
            .map(Draft::QuickActions),
    };
    let Some(draft) = draft else {
        return false;
    };
    show(root, Field::tab(key, kind), title, draft, window, cx)
}

/// The settings loop starts from the tile or tab held at the moment the chooser opens.
pub(super) enum SectionFor<'a> {
    NewTile(&'a GridKey),
    Add(&'a TileKey),
    Change(&'a TabKey),
}

pub(super) fn choose_section(
    root: &mut SplatRoot,
    target: SectionFor<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let field = match target {
        SectionFor::NewTile(grid) if arrange::acts_on(root, window, cx, grid.grid()) => {
            Field::NewSection(grid.grid().clone())
        }
        SectionFor::Add(tile)
            if (tile::plays_on(root, window, cx, tile.grid())
                || arrange::acts_on(root, window, cx, tile.grid()))
                && tabs::can_leave(root, tile, window, cx) =>
        {
            Field::AddSection(tile.grid().clone(), tile.tile().clone())
        }
        SectionFor::Change(tab)
            if tile::plays_on(root, window, cx, tab.grid())
                && tabs::can_leave(root, tab.tile_key(), window, cx) =>
        {
            Field::tab(tab, SettingsKind::Section)
        }
        _ => return,
    };
    let screen = &root.app.screen;
    let (title, draft) = match target {
        SectionFor::NewTile(grid) => {
            let Some(pending) = screen.pending(grid.clone(), |_| {
                Some(tiles::section::Settings::this_session())
            }) else {
                return;
            };
            let id = TileId(crate::hermetic::new_uuid().to_string());
            ("Section".to_owned(), SectionDraft::NewTile { pending, id })
        }
        SectionFor::Add(tile) => {
            let Some(pending) = screen.pending(tile.clone(), |_| {
                Some(tiles::section::Settings::this_session())
            }) else {
                return;
            };
            let previous = super::current_tab(root, tile).map(|key| key.tab().clone());
            (
                "Section".to_owned(),
                SectionDraft::Add { pending, previous },
            )
        }
        SectionFor::Change(tab) => {
            if super::current_tab(root, tab.tile_key()).as_ref() != Some(tab) {
                return;
            }
            let Some(pending) = screen.tab_settings(tab.clone(), tiles::section::Settings::of)
            else {
                return;
            };
            let title = screen
                .tab(tab)
                .expect("the held tab")
                .kind()
                .title()
                .to_string();
            (title, SectionDraft::Change(pending))
        }
    };
    let form = if draft.settings().unresolved(root).is_some() {
        SectionForm::Settings
    } else {
        SectionForm::Headings(kit::KeyList::default())
    };
    show(root, field, title, Draft::Section(draft, form), window, cx);
    cx.notify();
}

const CHANGE_SECTION: &str = "Change section";

pub(super) fn section_button(
    root: &SplatRoot,
    tab: &TabKey,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = format!("screen-change-section-{}", tab.element_name());
    kit::IconButton::new(
        id,
        crate::gui::icons::OUTLINE,
        SettingsKind::Section.action(),
    )
    .on_click(section_settings(root, tab, cx))
    .into_any_element()
}

pub(super) fn section_settings(
    root: &SplatRoot,
    tab: &TabKey,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let selected = tab.clone();
    tile::on(root, tab, cx, move |root, _, window, cx| {
        choose_section(root, SectionFor::Change(&selected), window, cx);
    })
}

pub(super) fn add_quick(
    root: &mut SplatRoot,
    grid: &GridKey,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(pending) = root.app.screen.pending(grid.clone(), |_| {
        Some(tiles::quick::Draft::of(&QuickActions::default()))
    }) else {
        return;
    };
    let id = TileId(crate::hermetic::new_uuid().to_string());
    show(
        root,
        Field::NewQuick(grid.grid().clone()),
        "Quick actions".into(),
        Draft::NewQuick { pending, id },
        window,
        cx,
    );
    cx.notify();
}

pub(super) fn quick_button(
    root: &SplatRoot,
    tab: &TabKey,
    cx: &mut Context<SplatRoot>,
) -> kit::Link {
    kit::Link::new(
        format!("screen-choose-actions-{}", tab.element_name()),
        SettingsKind::QuickActions.action(),
    )
    .on_click(quick_settings(root, tab, cx))
}

pub(super) fn quick_settings(
    root: &SplatRoot,
    tab: &TabKey,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let target = tab.clone();
    tile::on(root, tab, cx, move |root, _, window, cx| {
        if let Some(pending) = root
            .app
            .screen
            .tab_settings(target.clone(), tiles::quick::Draft::of)
        {
            show(
                root,
                Field::tab(&target, SettingsKind::QuickActions),
                "Quick actions".to_owned(),
                Draft::QuickActions(pending),
                window,
                cx,
            );
            cx.notify();
        }
    })
}

fn show(
    root: &mut SplatRoot,
    field: Field,
    title: String,
    draft: Draft,
    window: &Window,
    cx: &gpui::App,
) -> bool {
    let mut form = Form::Settings(Open {
        title,
        field,
        owner: FormOwner::new(),
        draft,
        refused: None,
    });
    root.pages.screen.resume(&mut form);
    super::mode(root, window, cx).open(form)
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
        Reason::ChangedOutside => (
            kit::Tone::Error,
            "DM screen.json changed outside Splat. Your last change was not saved.".to_owned(),
        ),
        Reason::NotSaved(error) => (
            kit::Tone::Error,
            format!("Could not save DM screen.json. {error}"),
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
    let (title, save_name) = match &open.draft {
        Draft::QuickActions(_) => ("Change actions".to_owned(), "Save actions"),
        Draft::NewQuick { .. } => ("Add quick actions".to_owned(), "Save actions"),
        Draft::Section(_, _) => (format!("{CHANGE_SECTION} · {}", open.title), "Save section"),
    };
    let refused = open.refused.clone();
    let thing = match open.draft {
        Draft::Section(SectionDraft::NewTile { .. }, _) | Draft::NewQuick { .. } => "grid",
        _ => "tile",
    };
    let owner = open.owner;
    let entity = cx.entity().downgrade();
    let picker = if let Draft::Section(draft, SectionForm::Headings(_)) = &open.draft {
        let title = match draft {
            SectionDraft::Add { .. } | SectionDraft::NewTile { .. } => "Add section",
            SectionDraft::Change(_) => CHANGE_SECTION,
        };
        Some((title, draft.settings().clone()))
    } else {
        None
    };
    let inline = if let Draft::Section(draft, SectionForm::Picking(_)) = &open.draft {
        Some(draft.settings().clone())
    } else {
        None
    };
    let quick_actions = matches!(draft(root), Some(DraftRef::QuickActions(_)));
    let picking = picker.is_some();
    let waits = if picking {
        None
    } else {
        section(root, None).and_then(Result::err)
    };
    let unresolved = unresolved_path(root);
    let mut dialog = if let Some((title, settings)) = picker {
        let mut dialog = kit::Dialog::new("screen-section-picker", title);
        if !matches!(refused, Some(Reason::Changed | Reason::Gone)) {
            let (choices, focus) = section_choices(root, &settings, owner, window, cx);
            dialog = dialog.child(choices);
            if let Some(focus) = focus {
                dialog = dialog.initial_focus(focus);
            }
        }
        dialog
    } else {
        let dialog = kit::Dialog::new("screen-settings", title);
        let dialog = if quick_actions {
            dialog.wide(crate::gui::theme::FORM_WIDTH * 2.0)
        } else {
            dialog
        };
        dialog.child(tiles::settings_form(root, window, cx)?)
    };
    if let Some(settings) = inline {
        let (list, _) = section_choices(root, &settings, owner, window, cx);
        dialog = dialog.child(list);
    }
    if let Some(reason) = waits {
        dialog = dialog.child(kit::secondary_text(reason));
    }
    let discard = || {
        kit::Button::destructive("screen-settings-discard", "Discard")
            .density(crate::gui::theme::Density::Read)
            .on_click(cx.listener(move |root, _, window, cx| owner.close(root, window, cx)))
    };
    // A refusal's choices are the message's (`kit::Message`): they start at its text, the safe
    // one first, then `L` before `Discard`.
    match &refused {
        Some(reason @ Reason::Changed) => {
            let keep = kit::Button::secondary("screen-settings-keep", "Keep editing")
                .density(crate::gui::theme::Density::Read)
                .on_click(cx.listener(move |root, _, window, cx| {
                    if let Some(open) = current(root, owner, window, cx) {
                        open.refused = None;
                    }
                    cx.notify();
                }));
            dialog = dialog.child(
                refusal(reason, thing)
                    .actions_under()
                    .action(keep)
                    .action(discard()),
            );
        }
        Some(reason @ Reason::Gone) => {
            dialog = dialog.child(refusal(reason, thing).actions_under().action(discard()));
        }
        other => {
            if let Some(reason) = other {
                dialog = dialog.child(refusal(reason, thing));
            }
            dialog = dialog.action(
                kit::Button::secondary("screen-settings-cancel", "Cancel").on_click(
                    cx.listener(move |root, _, window, cx| owner.close(root, window, cx)),
                ),
            );
            if picking {
                dialog = dialog.action(
                    kit::Button::quiet("screen-section-options", "Choose another note…").on_click(
                        cx.listener(move |root, _, window, cx| {
                            if let Some(open) = current(root, owner, window, cx) {
                                open.show_section(SectionForm::Settings);
                            }
                            cx.notify();
                        }),
                    ),
                );
            } else {
                let button = if unresolved.is_some() {
                    kit::Button::primary("screen-settings-save", "Save without a matching note")
                } else {
                    let target = entity.clone();
                    dialog = dialog.on_save(move |window, cx| {
                        let _ = target.update(cx, |root, cx| {
                            if unresolved_path(root).is_none() {
                                save(root, owner, None, window, cx)
                            }
                        });
                    });
                    kit::Button::primary("screen-settings-save", "Save")
                        .name(save_name)
                        .hint(save_name)
                        .key("Ctrl+S")
                };
                dialog = dialog.action(button.blocked(waits).on_click(cx.listener(
                    move |root, _, window, cx| {
                        if unresolved_path(root) == unresolved {
                            save(root, owner, None, window, cx);
                        } else {
                            cx.notify();
                        }
                    },
                )));
            }
        }
    }
    Some(
        dialog
            .on_escape(move |window, cx| {
                let _ = entity.update(cx, |root, cx| {
                    if let Some(open) = current(root, owner, window, cx)
                        && matches!(open.draft, Draft::Section(_, SectionForm::Picking(_)))
                    {
                        open.show_section(SectionForm::Settings);
                        cx.notify();
                    } else {
                        owner.escape(root, window, cx)
                    }
                });
            })
            .present(window, cx),
    )
}

pub(super) fn headings_button(
    root: &SplatRoot,
    unresolved: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    let owner = shown(root).expect("section form").owner;
    kit::Button::quiet("screen-section-headings", "")
        .icon(crate::gui::icons::DOWN)
        .density(Density::Read)
        .name("Headings of the note")
        .blocked(unresolved.then_some("Choose a note first."))
        .on_click(cx.listener(move |root, _, window, cx| {
            if let Some(open) = current(root, owner, window, cx)
                && let Draft::Section(_, form) = &mut open.draft
            {
                let next = match form {
                    SectionForm::Settings => {
                        let mut picker = kit::KeyList::default();
                        let focus = picker.focus_handle(cx, true);
                        window.focus(&focus, cx);
                        SectionForm::Picking(picker)
                    }
                    SectionForm::Picking(_) => SectionForm::Settings,
                    SectionForm::Headings(_) => return,
                };
                open.show_section(next);
                cx.notify();
            }
        }))
}

fn section_choices(
    root: &mut SplatRoot,
    settings: &tiles::section::Settings,
    owner: FormOwner,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<FocusHandle>) {
    let Some(note) = settings.offered(root) else {
        return (
            kit::secondary_text("Choose another note to see its headings.").into_any_element(),
            None,
        );
    };
    let caption = kit::secondary_text(note.found);
    let Some(headings) = note.headings else {
        return (caption.into_any_element(), None);
    };
    if headings.names.is_empty() {
        let words = kit::body_text("The note has no headings yet.");
        return (div().child(caption).child(words).into_any_element(), None);
    }
    let Some(open) = current(root, owner, window, cx) else {
        return (caption.into_any_element(), None);
    };
    let inline = matches!(open.draft, Draft::Section(_, SectionForm::Picking(_)));
    let Draft::Section(_, SectionForm::Headings(picker) | SectionForm::Picking(picker)) =
        &mut open.draft
    else {
        return (caption.into_any_element(), None);
    };
    let selected = settings.selected_heading(&headings);
    let count = headings.names.len();
    let active = picker.active(count).unwrap_or_else(|| {
        let at = selected.unwrap_or(0);
        picker.select(at);
        at
    });
    let rows = if inline { 4 } else { 10 };
    let reason = headings.blocked(&headings.names[active]);
    let focus = picker.focus_handle(cx, true);
    let keys = headings.clone();
    let entity = cx.entity().downgrade();
    let key = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        let Some(open) = current(root, owner, window, cx) else {
            return;
        };
        let Draft::Section(_, SectionForm::Headings(list) | SectionForm::Picking(list)) =
            &mut open.draft
        else {
            return;
        };
        match list.key(&event.keystroke, count, rows, false) {
            None => return,
            Some(kit::ListEffect::Select(_)) => {}
            Some(kit::ListEffect::Open(at)) => save(root, owner, Some(&keys.names[at]), window, cx),
        }
        cx.stop_propagation();
        cx.notify();
    });
    let Some(open) = current(root, owner, window, cx) else {
        return (caption.into_any_element(), None);
    };
    let Draft::Section(_, SectionForm::Headings(picker) | SectionForm::Picking(picker)) =
        &open.draft
    else {
        return (caption.into_any_element(), None);
    };
    let choices = picker.draw(
        "screen-section-heading-choices",
        "Headings",
        Density::Read.control(),
        (count, rows),
        move |range, _, _| {
            range
                .map(|at| {
                    use kit::WithTooltip as _;
                    let heading = headings.names[at].clone();
                    let blocked = headings.blocked(&heading);
                    let mark = div().w(crate::gui::theme::L).flex_none().when(
                        Some(at) == selected,
                        |mark| {
                            mark.child(kit::text::icon(
                                crate::gui::icons::OK,
                                Type::Body,
                                colors().text,
                            ))
                        },
                    );
                    let (label, color, hint) = match blocked {
                        Some(reason) => (
                            format!("{heading} · Repeated"),
                            colors().muted,
                            reason.to_owned(),
                        ),
                        None => (heading.clone(), colors().text, heading.clone()),
                    };
                    let row = kit::Row::new(
                        if inline {
                            format!("screen-section-headings-menu-{heading}")
                        } else {
                            format!("screen-section-heading-choice-{at}")
                        },
                        label.clone(),
                    )
                    .height(Density::Read.control())
                    .listed(kit::Listed::by_hand())
                    .selected(at == active)
                    .child(mark)
                    .child(
                        kit::text::one_line(Type::Body, color, label)
                            .id("heading-words")
                            .with_tooltip(hint),
                    );
                    if blocked.is_some() {
                        return row;
                    }
                    let entity = entity.clone();
                    row.on_click(move |_, window, cx| {
                        let _ = entity
                            .update(cx, |root, cx| save(root, owner, Some(&heading), window, cx));
                    })
                })
                .collect()
        },
        key,
    );
    (
        div()
            .when(!inline, |view| view.child(caption))
            .child(choices)
            .children(reason.map(kit::secondary_text))
            .into_any_element(),
        Some(focus),
    )
}

fn unresolved_path(root: &mut SplatRoot) -> Option<String> {
    let DraftRef::Section(settings) = draft(root)? else {
        return None;
    };
    settings.clone().unresolved(root)
}

/// Commit the draft: a successful choice closes it, and a refusal keeps it with its reason.
fn save(
    root: &mut SplatRoot,
    owner: FormOwner,
    heading: Option<&str>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.page != crate::Page::Screen {
        return;
    }
    let checked = section(root, heading);
    let ground = super::ground(root, window, cx);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    let Some(Form::Settings(open)) = owner.current(mode) else {
        return;
    };
    if matches!(open.refused, Some(Reason::Changed | Reason::Gone)) {
        return;
    }
    if let (Draft::Section(draft, SectionForm::Picking(_)), Some(words)) =
        (&mut open.draft, heading)
    {
        if checked.is_some_and(|result| result.is_ok()) {
            draft.settings_mut().choose(words);
            open.show_section(SectionForm::Settings);
            root.pages.screen.edited();
            cx.notify();
        }
        return;
    }
    let added = match &open.draft {
        Draft::Section(SectionDraft::NewTile { id, .. }, _) | Draft::NewQuick { id, .. } => {
            Some((open.grid().clone(), id.clone()))
        }
        _ => None,
    };
    let result = match (&mut open.draft, heading, checked) {
        (Draft::Section(draft, SectionForm::Headings(_)), Some(_), Some(Ok(section)))
        | (
            Draft::Section(draft, SectionForm::Settings | SectionForm::Picking(_)),
            None,
            Some(Ok(section)),
        ) => {
            let Some(result) = draft.save(&mut root.app.screen, section) else {
                return;
            };
            result
        }
        (Draft::NewQuick { pending, id }, None, _) => {
            let kind = Kind::QuickActions(pending.draft().settings());
            let Some(grid) = pending.was() else { return };
            let tile = Tile::new(id.clone(), grid.first_free(kind.spec().default), kind);
            root.app
                .screen
                .commit_pending(pending, OnGrid::AddTile(tile))
        }
        (Draft::QuickActions(draft), None, _) => {
            let settings = draft.draft().settings();
            root.app.screen.commit_pending(draft, settings)
        }
        _ => return,
    };
    match result {
        Ok(result) => {
            root.pages
                .screen
                .finish_edit(owner, &ground, &root.app.screen);
            if matches!(result, crate::screen::Committed::Written)
                && let Some((grid, id)) = added
            {
                if let Some(crate::screen::View::Grid(shown)) = super::view(root)
                    && let Some(key) = shown.tile_key(&id)
                {
                    let target = root.pages.screen.tile(&key, cx).focus.clone();
                    window.focus(&target, cx);
                }
                root.pages.screen.grid(&grid).reveal = Some(id);
            }
            super::tab_changed(root, Ok::<_, Reason>(result), window, cx);
        }
        Err(reason) => open.refused = Some(reason),
    }
    cx.notify();
}
