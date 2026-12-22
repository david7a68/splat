//! The form of the DM screen: a grid's name, a section's note and heading, or quick actions.
use super::{Loaded, acts_on, arrange, tabs, tiles};
use crate::gui::theme::{Density, L, Type, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Kind, TabKey, Tile, TileKey};
use crate::trackers::ActionRef;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FocusHandle, Window, div};
use serde::{Deserialize, Serialize};
use tiles::section::Settings;

mod recovery;
pub(super) use recovery::open_draft;

#[derive(Clone, Copy, Debug, PartialOrd, Ord, Eq, PartialEq, Serialize, Deserialize)]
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

/// What a form edits, by ids. Drafts on disk have it.
#[derive(Clone, Debug, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Field {
    Name(String),
    NewSection(String),
    NewQuick(String),
    AddSection(String, String),
    Tab(String, String, String, SettingsKind),
}

impl Field {
    pub(super) fn tab(key: &TabKey, kind: SettingsKind) -> Self {
        let TileKey { grid, tile } = key.tile.clone();
        Self::Tab(grid, tile, key.tab.clone(), kind)
    }

    pub(super) fn grid(&self) -> &String {
        match self {
            Self::Name(grid)
            | Self::NewSection(grid)
            | Self::NewQuick(grid)
            | Self::AddSection(grid, _)
            | Self::Tab(grid, ..) => grid,
        }
    }

    fn tile(&self) -> Option<TileKey> {
        let (Self::AddSection(grid, tile) | Self::Tab(grid, tile, ..)) = self else {
            return None;
        };
        Some(TileKey {
            grid: grid.clone(),
            tile: tile.clone(),
        })
    }

    fn tab_key(&self) -> Option<TabKey> {
        let Self::Tab(_, _, tab, _) = self else {
            return None;
        };
        Some(self.tile()?.with(tab))
    }

    /// The value in the file now. None when its object is gone.
    fn value(&self, screen: &crate::screen::DmScreen) -> Option<Value> {
        let held = screen.screen().ok()?.grid(self.grid())?;
        match self {
            Self::Name(_) => Some(Value::Name(held.name.clone())),
            Self::NewQuick(_) => Some(Value::Quick(Vec::new())),
            Self::NewSection(_) => Some(Value::Section(Settings::this_session())),
            Self::AddSection(_, tile) => {
                held.tile(tile)?;
                Some(Value::Section(Settings::this_session()))
            }
            Self::Tab(_, tile, tab, kind) => match (&held.tile(tile)?.tab(tab)?.kind, kind) {
                (Kind::Section(section), SettingsKind::Section) => {
                    Some(Value::Section(Settings::of(section)))
                }
                (Kind::QuickActions(actions), SettingsKind::QuickActions) => {
                    Some(Value::Quick(actions.clone()))
                }
                _ => None,
            },
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) enum Value {
    Name(String),
    Section(Settings),
    Quick(Vec<ActionRef>),
}

/// Unsaved forms: the value when opened, and the DM's.
pub(super) type Edits = std::collections::BTreeMap<Field, (Value, Value)>;

/// The headings to choose from: in place of the form, or under its heading field.
enum Pick {
    Whole(kit::KeyList),
    Under(kit::KeyList),
}

enum Refused {
    Changed,
    Gone,
    Words(String),
}

pub(crate) struct Form {
    pub(super) field: Field,
    title: String,
    was: Value,
    pub(super) draft: Value,
    pick: Option<Pick>,
    refused: Option<Refused>,
    focus: bool,
    /// The grid is new: Cancel keeps its first name.
    pub(super) added: bool,
}

impl Form {
    fn stopped(&self) -> bool {
        matches!(self.refused, Some(Refused::Changed | Refused::Gone))
    }

    fn list(&mut self) -> Option<&mut kit::KeyList> {
        match self.pick.as_mut()? {
            Pick::Whole(list) | Pick::Under(list) => Some(list),
        }
    }
}

/// Open a form, with the words that an earlier one kept. `pick` starts at the headings.
pub(super) fn open(
    root: &mut SplatRoot,
    field: Field,
    pick: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let in_play = matches!(field, Field::AddSection(..) | Field::Tab(..));
    if !acts_on(root, field.grid(), true) && !(in_play && acts_on(root, field.grid(), false)) {
        return;
    }
    if let Some(tile) = field.tile()
        && !tabs::can_leave(root, &tile, window, cx)
    {
        return;
    }
    let Some(was) = field.value(&root.app.screen) else {
        return;
    };
    let tab = field.tab_key();
    let kind = tab.and_then(|key| Some(&root.app.screen.tab(&key)?.kind));
    let title = kind.map_or_else(|| "Section".to_owned(), |kind| kind.title().to_string());
    let mut form = Form {
        title,
        draft: was.clone(),
        was,
        pick: None,
        refused: None,
        focus: true,
        added: false,
        field,
    };
    let edits = &mut root.pages.screen.loaded().edits;
    let kept = edits.get(&form.field).cloned();
    match kept {
        Some((_, draft)) if draft == form.was => {
            edits.remove(&form.field);
        }
        Some((before, draft)) => {
            form.draft = draft;
            form.refused = (before != form.was).then_some(Refused::Changed);
        }
        None => {}
    }
    if pick
        && form.draft == form.was
        && let Value::Section(section) = &form.draft
        && section.unresolved(root).is_none()
    {
        form.pick = Some(Pick::Whole(kit::KeyList::default()));
    }
    root.pages.screen.arrange.drag = None;
    root.pages.screen.form = Some(form);
    cx.notify();
}

/// Close the form. Its words go with it.
fn close(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    if let Some(form) = root.pages.screen.form.take() {
        root.pages.screen.loaded().edits.remove(&form.field);
    }
    cx.notify();
}

fn escape(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    match &mut root.pages.screen.form {
        Some(form) if matches!(form.pick, Some(Pick::Under(_))) => form.pick = None,
        // A refused edit stays for the next time that the form opens.
        Some(form) if form.refused.is_some() => root.pages.screen.form = None,
        _ => close(root, cx),
    }
    cx.notify();
}

/// Keep what the DM typed, for a close or a crash.
fn edited(root: &mut SplatRoot) {
    let state = &mut root.pages.screen;
    let Some(form) = &mut state.form else { return };
    let edits = &mut state.loaded.get_or_insert_with(Loaded::default).edits;
    if form.was == form.draft {
        edits.remove(&form.field);
    } else {
        let edit = (form.was.clone(), form.draft.clone());
        edits.insert(form.field.clone(), edit);
    }
}

/// A handler that changes the draft of the open form.
pub(super) fn on_draft<E: ?Sized + 'static>(
    cx: &Context<SplatRoot>,
    change: impl Fn(&mut Value, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    kit::on_edit(cx, move |root, event: &E| {
        if let Some(form) = root
            .pages
            .screen
            .form
            .as_mut()
            .filter(|form| !form.stopped())
        {
            form.refused = None;
            change(&mut form.draft, event);
            edited(root);
        }
    })
}

/// A press that opens the settings of a tab in Play.
pub(super) fn on_settings(
    tab: &TabKey,
    kind: SettingsKind,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let field = Field::tab(tab, kind);
    super::tile::on(tab, cx, move |root, _, window, cx| {
        open(root, field.clone(), true, window, cx);
    })
}

pub(super) fn section_button(tab: &TabKey, cx: &mut Context<SplatRoot>) -> AnyElement {
    let id = format!("screen-change-section-{}", tab.element_name());
    kit::IconButton::new(id, icons::OUTLINE, SettingsKind::Section.action())
        .on_click(on_settings(tab, SettingsKind::Section, cx))
        .into_any_element()
}

pub(super) fn quick_button(tab: &TabKey, cx: &mut Context<SplatRoot>) -> kit::Link {
    let id = format!("screen-choose-actions-{}", tab.element_name());
    kit::Link::new(id, SettingsKind::QuickActions.action()).on_click(on_settings(
        tab,
        SettingsKind::QuickActions,
        cx,
    ))
}

fn section(root: &SplatRoot) -> Option<Settings> {
    match &root.pages.screen.form.as_ref()?.draft {
        Value::Section(section) => Some(section.clone()),
        _ => None,
    }
}

/// The path of the draft's note when no note is there.
fn unresolved(root: &mut SplatRoot) -> Option<String> {
    section(root)?.unresolved(root)
}

fn refusal(refused: &Refused, thing: &str, cx: &mut Context<SplatRoot>) -> kit::Message {
    let words = match refused {
        Refused::Words(words) => return kit::Message::new(kit::Tone::Error, words.clone()),
        Refused::Gone => format!("This {thing} is no longer in DM screen.json."),
        Refused::Changed => {
            format!("This {thing} changed in DM screen.json since you opened it.")
        }
    };
    let mut message = kit::Message::new(kit::Tone::Warning, words).actions_under();
    if matches!(refused, Refused::Changed) {
        let keep = kit::on_edit(cx, |root: &mut SplatRoot, _: &gpui::ClickEvent| {
            let screen = &root.app.screen;
            if let Some(form) = &mut root.pages.screen.form
                && let Some(now) = form.field.value(screen)
            {
                form.was = now;
                form.refused = None;
            }
            edited(root);
        });
        let button = kit::Button::secondary("screen-settings-keep", "Keep editing");
        message = message.action(button.density(Density::Read).on_click(keep));
    }
    message.action(
        kit::Button::destructive("screen-settings-discard", "Discard")
            .density(Density::Read)
            .on_click(cx.listener(|root, _, _, cx| close(root, cx))),
    )
}

pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = root.pages.screen.form.as_mut()?;
    let focus = std::mem::take(&mut form.focus);
    let (field, draft) = (form.field.clone(), form.draft.clone());
    let picking = matches!(form.pick, Some(Pick::Whole(_)));
    let under = matches!(form.pick, Some(Pick::Under(_)));
    let stopped = form.stopped();
    let (mut cancel, mut waits, mut missing) = ("Cancel".to_owned(), None, None);
    let mut dialog = match &draft {
        Value::Name(words) => {
            if form.added
                && let Value::Name(was) = &form.was
            {
                cancel = format!("Keep {was}");
            }
            let input = kit::TextField::new("screen-rename-name", words.clone())
                .name("Name")
                .focus_selected(focus)
                .on_change(on_draft(cx, |draft, words: &str| {
                    *draft = Value::Name(words.to_owned());
                }))
                .on_enter(kit::on_window_act(cx, |root, window, cx| {
                    save(root, None, window, cx);
                }));
            let dialog = kit::Dialog::new("screen-rename-grid", "Rename grid");
            dialog.child(kit::field("Name", None, None, input))
        }
        Value::Quick(actions) => {
            let title = match field {
                Field::NewQuick(_) => "Add quick actions",
                _ => "Change actions",
            };
            kit::Dialog::new("screen-settings", title)
                .wide(crate::gui::theme::FORM_WIDTH * 2.0)
                .child(tiles::quick::form(root, actions, window, cx))
        }
        Value::Section(settings) if picking => {
            let title = match field {
                Field::Tab(..) => "Change section",
                _ => "Add section",
            };
            let mut dialog = kit::Dialog::new("screen-section-picker", title);
            if !stopped {
                let (choices, focus) = headings(root, settings, cx);
                dialog = dialog.child(choices);
                if let Some(focus) = focus {
                    dialog = dialog.initial_focus(focus);
                }
            }
            dialog
        }
        Value::Section(settings) => {
            let title = format!("Change section · {}", form.title);
            waits = settings.for_heading(root, None).err();
            missing = settings.unresolved(root);
            let form = tiles::section::settings_form(root, settings, cx);
            let dialog = kit::Dialog::new("screen-settings", title).children(form);
            dialog.children(under.then(|| headings(root, settings, cx).0))
        }
    };
    dialog = dialog.children(waits.map(kit::secondary_text));
    let form = root.pages.screen.form.as_ref()?;
    let thing = match field {
        Field::Tab(..) | Field::AddSection(..) => "tile",
        _ => "grid",
    };
    dialog = dialog.children(form.refused.as_ref().map(|why| refusal(why, thing, cx)));
    if !stopped {
        dialog = dialog.action(
            kit::Button::secondary("screen-settings-cancel", cancel)
                .on_click(cx.listener(|root, _, _, cx| close(root, cx))),
        );
        dialog = if picking {
            let other = kit::Button::quiet("screen-section-options", "Choose another note…");
            dialog.action(other.on_click(kit::clicked(cx, |root| {
                if let Some(form) = &mut root.pages.screen.form {
                    form.pick = None;
                }
            })))
        } else {
            let button = match &draft {
                Value::Name(_) => kit::Button::primary("screen-rename-save", "Rename"),
                _ if missing.is_some() => {
                    kit::Button::primary("screen-settings-save", "Save without a matching note")
                }
                _ => {
                    let name = match &draft {
                        Value::Quick(_) => "Save actions",
                        _ => "Save section",
                    };
                    dialog = dialog.on_save(kit::on_window_act(cx, |root, window, cx| {
                        if unresolved(root).is_none() {
                            save(root, None, window, cx);
                        }
                    }));
                    let button = kit::Button::primary("screen-settings-save", "Save");
                    button.name(name).hint(name).key("Ctrl+S")
                }
            };
            let press = cx.listener(move |root, _, window, cx| {
                // The button says that the note is missing: save only what it said.
                if unresolved(root) == missing {
                    save(root, None, window, cx);
                }
                cx.notify();
            });
            dialog.action(button.blocked(waits).on_click(press))
        };
    }
    let escape = kit::on_window_act(cx, |root, _, cx| escape(root, cx));
    Some(dialog.on_escape(escape).present(window, cx))
}

/// The button in the heading field that shows the note's headings under it.
pub(super) fn headings_button(unresolved: bool, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("screen-section-headings", "")
        .icon(icons::DOWN)
        .density(Density::Read)
        .name("Headings of the note")
        .blocked(unresolved.then_some("Choose a note first."))
        .on_click(cx.listener(|root, _, window, cx| {
            if let Some(form) = &mut root.pages.screen.form {
                form.pick = match form.pick {
                    Some(_) => None,
                    None => {
                        let mut list = kit::KeyList::default();
                        window.focus(&list.focus_handle(cx, true), cx);
                        Some(Pick::Under(list))
                    }
                };
            }
            cx.notify();
        }))
}

/// The headings of the draft's note, one of which the DM picks.
fn headings(
    root: &mut SplatRoot,
    settings: &Settings,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<FocusHandle>) {
    let Some(note) = settings.offered(root) else {
        let words = "Choose another note to see its headings.";
        return (kit::secondary_text(words).into_any_element(), None);
    };
    let caption = kit::secondary_text(note.found);
    let Some(headings) = note.headings else {
        return (caption.into_any_element(), None);
    };
    let count = headings.names.len();
    let form = root.pages.screen.form.as_mut();
    let under = form
        .as_ref()
        .is_some_and(|form| matches!(form.pick, Some(Pick::Under(_))));
    let Some(list) = form.and_then(Form::list).filter(|_| count > 0) else {
        let words = kit::body_text("The note has no headings yet.");
        return (div().child(caption).child(words).into_any_element(), None);
    };
    let selected = settings.selected_heading(&headings);
    let active = list.active(count).unwrap_or_else(|| {
        list.select(selected.unwrap_or(0));
        selected.unwrap_or(0)
    });
    let rows = if under { 4 } else { 10 };
    let reason = headings.blocked(&headings.names[active]);
    let focus = list.focus_handle(cx, true);
    let keys = headings.clone();
    let key = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        let list = root.pages.screen.form.as_mut().and_then(Form::list);
        match list.and_then(|list| list.key(&event.keystroke, count, rows, false)) {
            None => return,
            Some(kit::ListEffect::Select(_)) => {}
            Some(kit::ListEffect::Open(at)) => save(root, Some(&keys.names[at]), window, cx),
        }
        cx.stop_propagation();
        cx.notify();
    });
    let entity = cx.entity().downgrade();
    let row = move |at: usize| {
        let heading = headings.names[at].clone();
        let blocked = headings.blocked(&heading);
        let (label, color, hint) = match blocked {
            Some(why) => (
                format!("{heading} · Repeated"),
                colors().muted,
                why.to_owned(),
            ),
            None => (heading.clone(), colors().text, heading.clone()),
        };
        let id = match under {
            true => format!("screen-section-headings-menu-{heading}"),
            false => format!("screen-section-heading-choice-{at}"),
        };
        let mark =
            (Some(at) == selected).then(|| kit::text::icon(icons::OK, Type::Body, colors().text));
        let words = kit::text::one_line(Type::Body, color, label.clone()).id("heading-words");
        let row = kit::Row::new(id, label)
            .height(Density::Read.control())
            .listed(kit::Listed::by_hand())
            .selected(at == active)
            .child(div().w(L).flex_none().children(mark))
            .child(kit::WithTooltip::with_tooltip(words, hint));
        if blocked.is_some() {
            return row;
        }
        let entity = entity.clone();
        row.on_click(move |_, window, cx| {
            let _ = entity.update(cx, |root, cx| save(root, Some(&heading), window, cx));
        })
    };
    let list = root.pages.screen.form.as_mut().and_then(Form::list);
    let list = list.map(|list| {
        list.draw(
            "screen-section-heading-choices",
            "Headings",
            Density::Read.control(),
            (count, rows),
            move |range, _, _| range.map(&row).collect(),
            key,
        )
    });
    let body = div()
        .children((!under).then_some(caption))
        .children(list)
        .children(reason.map(kit::secondary_text));
    (body.into_any_element(), Some(focus))
}

/// Write the draft, or the picked heading. A refusal keeps the form with its reason.
pub(super) fn save(
    root: &mut SplatRoot,
    heading: Option<&str>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    cx.notify();
    let Some(form) = root
        .pages
        .screen
        .form
        .as_mut()
        .filter(|form| !form.stopped())
    else {
        return;
    };
    let (field, was, draft) = (form.field.clone(), form.was.clone(), form.draft.clone());
    let under = matches!(form.pick, Some(Pick::Under(_)));
    let kind = match &draft {
        Value::Name(_) => None,
        Value::Quick(actions) => Some(Kind::QuickActions(actions.clone())),
        Value::Section(section) => match section.for_heading(root, heading) {
            Ok(section) => Some(Kind::Section(section)),
            Err(_) => return,
        },
    };
    let Some(form) = &mut root.pages.screen.form else {
        return;
    };
    if under && let (Some(heading), Value::Section(section)) = (heading, &mut form.draft) {
        section.choose(heading);
        form.pick = None;
        return edited(root);
    }
    let now = field.value(&root.app.screen);
    if root.app.screen.screen().is_ok() && now.as_ref() != Some(&was) {
        form.refused = Some(match now {
            Some(_) => Refused::Changed,
            None => Refused::Gone,
        });
        return;
    }
    match write(root, &field, &draft, kind) {
        Err(why) => {
            // The form is not drawn while the file cannot be read.
            if root.app.screen.screen().is_err() {
                root.app.screen.acts.refuse(why.clone());
            }
            if let Some(form) = &mut root.pages.screen.form {
                form.refused = Some(Refused::Words(why));
            }
        }
        Ok(tab) => {
            close(root, cx);
            match (tab, field) {
                (Some(tab), Field::AddSection(..)) => {
                    super::select_tab(root, &tab.tile, Some(tab.tab), window, cx);
                }
                (Some(tab), _) => arrange::focus(root, &tab.tile, window, cx),
                (None, Field::Tab(..)) => root.place_lookup(window, cx),
                _ => {}
            }
        }
    }
}

/// The write of each field. The answer is a tab that it made.
fn write(
    root: &mut SplatRoot,
    field: &Field,
    draft: &Value,
    kind: Option<Kind>,
) -> Result<Option<TabKey>, String> {
    let shown = field
        .tile()
        .and_then(|tile| super::current_tab(root, &tile));
    let screen = &mut root.app.screen;
    match (field, kind) {
        (Field::Name(grid), _) => {
            if let Value::Name(name) = draft {
                screen.rename_grid(grid, name)?;
            }
        }
        (Field::NewSection(_) | Field::NewQuick(_), Some(kind)) => {
            let tile = arrange::add_to_free_space(root, field.grid(), Some(kind))?;
            return Ok(Some(tile.with(Tile::FIRST_TAB)));
        }
        (Field::AddSection(..), Some(kind)) => {
            let tile = field.tile().ok_or("No tile.")?;
            return screen
                .add_tab(&tile, kind, shown.map(|tab| tab.tab))
                .map(Some);
        }
        (Field::Tab(..), Some(kind)) => {
            let key = field.tab_key().ok_or("No tab.")?;
            let was = screen.tab(&key).map(|tab| tab.kind.clone());
            screen.set_kind(&key, &was.ok_or("No tab.")?, kind)?;
        }
        _ => {}
    }
    Ok(None)
}
