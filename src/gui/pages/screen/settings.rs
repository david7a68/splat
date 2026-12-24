//! The form of the DM screen: a grid's name, a section's note and heading, or quick actions.
use super::{Loaded, acts_on, arrange, placement, tabs, tiles};
use crate::gui::theme::{Density, L, Type, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{DmScreen, Kind, New, QUICK_MOST, Tab, TabKey, TileKey};
use crate::trackers::ActionRef;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FocusHandle, Window, div};
use serde::{Deserialize, Serialize};
use tiles::section::Settings;

mod recovery;
pub(super) use recovery::open_draft;
pub(crate) use recovery::resume_draft;

#[derive(Clone, Copy, Debug, PartialOrd, Ord, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum SettingsKind {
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
pub(crate) enum Field {
    Name(String),
    /// A grid that is not there yet, from the page of another grid.
    NewGrid(String),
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
            | Self::NewGrid(grid)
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
        match self {
            Self::Tab(_, _, tab, _) => Some(self.tile()?.with(tab)),
            _ => None,
        }
    }

    /// The whole tab, with the fields that the form does not show.
    fn tab_now(&self, screen: &DmScreen) -> Option<Tab> {
        screen.tab(&self.tab_key()?).cloned()
    }

    fn value(&self, screen: &DmScreen) -> Option<Value> {
        let held = screen.screen().ok()?.grid(self.grid())?;
        match self {
            Self::Name(_) => Some(Value::Name(held.name.clone())),
            Self::NewGrid(_) => Some(Value::Name(screen.new_grid_name())),
            Self::NewQuick(_) => Some(Value::Quick(Vec::new())),
            Self::NewSection(_) => Some(Value::Section(Settings::default())),
            Self::AddSection(_, tile) => {
                let there = held.tile(tile).is_some();
                there.then(|| Value::Section(Settings::default()))
            }
            Self::Tab(_, tile, tab, kind) => match (&held.tile(tile)?.tab(tab)?.kind, kind) {
                (Kind::Section(at), SettingsKind::Section) => {
                    Some(Value::Section(Settings::of(at)))
                }
                (Kind::QuickActions(actions), SettingsKind::QuickActions) => {
                    let keyed = actions.iter().take(QUICK_MOST);
                    Some(Value::Quick(keyed.cloned().collect()))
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

pub(super) type Edits = std::collections::BTreeMap<Field, (Value, Value)>;

enum Refused {
    Changed,
    Gone,
    Words(String),
}

pub(crate) struct Form {
    pub(super) field: Field,
    title: String,
    was: Value,
    tab: Option<Tab>,
    pub(super) draft: Value,
    pick: Option<kit::KeyList>,
    /// The headings opened from the form: a pick fills it, and Save writes.
    fills: bool,
    refused: Option<Refused>,
    pub(super) focus: bool,
    /// The free cell for the new tile.
    pub(super) at: Option<arrange::FreeCell>,
}

impl Form {
    fn stopped(&self) -> bool {
        matches!(self.refused, Some(Refused::Changed | Refused::Gone))
    }

    /// The file's actions past the ninth, which have no key. Save writes them back as they are.
    fn rest(&self) -> &[ActionRef] {
        match self.tab.as_ref().map(|tab| &tab.kind) {
            Some(Kind::QuickActions(actions)) => actions.get(QUICK_MOST..).unwrap_or_default(),
            _ => &[],
        }
    }
}

pub(super) fn open(
    root: &mut SplatRoot,
    field: Field,
    pick: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let in_play = matches!(
        field,
        Field::Name(_) | Field::AddSection(..) | Field::Tab(..)
    );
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
        tab: field.tab_now(&root.app.screen),
        pick: None,
        fills: false,
        refused: None,
        focus: true,
        at: None,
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
        form.pick = Some(kit::KeyList::default());
    }
    root.pages.screen.arrange.drag = None;
    root.pages.screen.form = Some(form);
    cx.notify();
}

fn close(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    if let Some(form) = root.pages.screen.form.take() {
        root.pages.screen.loaded().edits.remove(&form.field);
    }
    cx.notify();
}

fn escape(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    match &mut root.pages.screen.form {
        Some(form) if form.pick.is_some() && form.fills => form.pick = None,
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

pub(super) fn on_draft<E: ?Sized + 'static>(
    cx: &Context<SplatRoot>,
    change: impl Fn(&mut Value, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    kit::on_edit(cx, move |root, event: &E| {
        let form = root.pages.screen.form.as_mut();
        if let Some(form) = form.filter(|form| !form.stopped()) {
            form.refused = None;
            change(&mut form.draft, event);
            edited(root);
        }
    })
}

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

pub(super) fn quick_button(tab: &TabKey, cx: &Context<SplatRoot>) -> kit::Link {
    let id = format!("screen-choose-actions-{}", tab.element_name());
    let kind = SettingsKind::QuickActions;
    kit::Link::new(id, kind.action()).on_click(on_settings(tab, kind, cx))
}

fn unresolved(root: &mut SplatRoot) -> Option<String> {
    match root.pages.screen.form.as_ref()?.draft.clone() {
        Value::Section(section) => section.unresolved(root),
        _ => None,
    }
}

/// The DM keeps the draft over what the file holds now.
fn keep(root: &mut SplatRoot) {
    let screen = &root.app.screen;
    if let Some(form) = &mut root.pages.screen.form
        && let Some(now) = form.field.value(screen)
    {
        (form.was, form.tab) = (now, form.field.tab_now(screen));
        form.refused = None;
    }
    edited(root);
}

fn refusal(refused: &Refused, thing: &str, cx: &mut Context<SplatRoot>) -> kit::Message {
    let words = match refused {
        Refused::Words(words) => return kit::Message::new(kit::Tone::Error, words.clone()),
        Refused::Gone => format!("This {thing} is no longer in DM screen.json."),
        Refused::Changed => format!("This {thing} changed in DM screen.json since you opened it."),
    };
    let mut message = kit::Message::new(kit::Tone::Warning, words).actions_under();
    if matches!(refused, Refused::Changed) {
        let edit = kit::Button::secondary("screen-settings-keep", "Keep editing");
        let edit = edit.on_click(kit::clicked(cx, keep));
        let words = crate::design::OVERWRITE_DRAFT;
        let write = kit::Button::secondary("screen-settings-overwrite", words);
        let write = write.on_click(cx.listener(|root, _, window, cx| {
            keep(root);
            if unresolved(root).is_none() {
                save(root, None, window, cx);
            }
            cx.notify();
        }));
        message = message.action(edit.density(Density::Read));
        message = message.action(write.density(Density::Read));
    }
    let discard = kit::Button::destructive("screen-settings-discard", "Discard");
    let discard = discard.on_click(cx.listener(|root, _, _, cx| close(root, cx)));
    message.action(discard.density(Density::Read))
}

pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = root.pages.screen.form.as_mut()?;
    let focus = std::mem::take(&mut form.focus);
    let (field, draft) = (form.field.clone(), form.draft.clone());
    let picking = form.pick.is_some();
    let stopped = form.stopped();
    let rest = form.rest().to_vec();
    let (mut waits, mut missing) = (None, None);
    let new_grid = matches!(field, Field::NewGrid(_));
    let mut dialog = match &draft {
        Value::Name(words) => {
            let input = kit::TextField::new("screen-rename-name", words.clone())
                .name("Name")
                .focus_selected(focus)
                .on_change(on_draft(cx, |draft, words: &str| {
                    *draft = Value::Name(words.to_owned());
                }))
                .on_enter(kit::on_window_act(cx, |root, window, cx| {
                    save(root, None, window, cx);
                }));
            let title = if new_grid { "Add grid" } else { "Rename grid" };
            let dialog = kit::Dialog::new("screen-rename-grid", title);
            dialog.child(kit::field("Name", None, None, input))
        }
        Value::Quick(actions) => {
            let title = match field {
                Field::NewQuick(_) => "Add quick actions",
                _ => "Change actions",
            };
            kit::Dialog::new("screen-settings", title)
                .wide(crate::gui::theme::FORM_WIDTH * 2.0)
                .child(tiles::quick::form(root, (actions, &rest), window, cx))
        }
        Value::Section(settings) if picking => {
            let title = match field {
                Field::Tab(..) => "Change section",
                _ => "Add section",
            };
            let dialog = kit::Dialog::new("screen-section-picker", title);
            match (!stopped).then(|| headings(root, settings, cx)) {
                Some((choices, Some(focus))) => dialog.child(choices).initial_focus(focus),
                Some((choices, None)) => dialog.child(choices),
                None => dialog,
            }
        }
        Value::Section(settings) => {
            let title = format!("Change section · {}", form.title);
            waits = settings.for_heading(root, None).err();
            missing = settings.unresolved(root);
            let form = tiles::section::settings_form(root, settings, cx);
            kit::Dialog::new("screen-settings", title).children(form)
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
            kit::Button::secondary("screen-settings-cancel", "Cancel")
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
                Value::Name(_) => {
                    let words = if new_grid { "Add grid" } else { "Rename" };
                    kit::Button::primary("screen-rename-save", words)
                }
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

pub(super) fn headings_button(unresolved: bool, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("screen-section-headings", "")
        .icon(icons::DOWN)
        .density(Density::Read)
        .name("Headings of the note")
        .blocked(unresolved.then_some("Choose a note first."))
        .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
            if let Some(form) = &mut root.pages.screen.form {
                (form.pick, form.fills) = (Some(kit::KeyList::default()), true);
            }
        }))
}

fn picker(root: &mut SplatRoot) -> Option<&mut kit::KeyList> {
    root.pages.screen.form.as_mut()?.pick.as_mut()
}

fn picked(root: &mut SplatRoot, heading: &str, window: &mut Window, cx: &mut Context<SplatRoot>) {
    match &mut root.pages.screen.form {
        Some(form) if form.fills => {
            if let Value::Section(section) = &mut form.draft {
                heading.clone_into(&mut section.heading);
            }
            (form.pick, form.refused) = (None, None);
            edited(root);
            cx.notify();
        }
        _ => save(root, Some(heading), window, cx),
    }
}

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
    let Some(list) = picker(root).filter(|_| count > 0) else {
        let words = kit::body_text("The note has no headings yet.");
        return (div().child(caption).child(words).into_any_element(), None);
    };
    let selected = settings.selected_heading(&headings);
    let active = list.active(count).unwrap_or_else(|| {
        list.select(selected.unwrap_or(0));
        selected.unwrap_or(0)
    });
    let reason = headings.blocked(&headings.names[active]);
    let focus = list.focus_handle(cx);
    let keys = headings.clone();
    let key = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
        let taken = picker(root).and_then(|list| {
            let command = list.key(&event.keystroke, count, 10, false)?;
            Some((command, list.active(count)?))
        });
        match taken {
            None => return,
            Some((kit::ListCommand::Open, at)) => picked(root, &keys.names[at], window, cx),
            Some(_) => {}
        }
        cx.stop_propagation();
        cx.notify();
    });
    let enter = cx.listener(move |root, (), window, cx| {
        if let Some(list) = picker(root) {
            list.enter(count, window, cx);
        }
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
        let id = format!("screen-section-heading-choice-{heading}");
        let mark = || kit::text::icon(icons::OK, Type::Body, colors().text);
        let mark = (Some(at) == selected).then(mark);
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
            let _ = entity.update(cx, |root, cx| picked(root, &heading, window, cx));
        })
    };
    let list = picker(root).map(|list| {
        list.draw(
            ("screen-section-heading-choices".into(), "Headings".into()),
            Density::Read.control(),
            (count, 10),
            move |range, _, _| range.map(&row).collect(),
            (key, enter),
            cx,
        )
    });
    let body = div()
        .child(caption)
        .children(list)
        .children(reason.map(kit::secondary_text));
    (body.into_any_element(), Some(focus))
}

pub(super) fn save(
    root: &mut SplatRoot,
    heading: Option<&str>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    cx.notify();
    let form = root.pages.screen.form.as_ref();
    let Some(form) = form.filter(|form| !form.stopped()) else {
        return;
    };
    let (field, was, draft) = (form.field.clone(), form.was.clone(), form.draft.clone());
    let (tab, rest) = (form.tab.clone(), form.rest().to_vec());
    let kind = match &draft {
        Value::Name(_) => None,
        Value::Quick(actions) => {
            let actions = actions.iter().chain(&rest).cloned();
            Some(Kind::QuickActions(actions.collect()))
        }
        Value::Section(section) => match section.for_heading(root, heading) {
            Ok(section) => Some(Kind::Section(section)),
            Err(_) => return,
        },
    };
    let screen = &root.app.screen;
    let now = field.value(screen);
    let changed = now.as_ref() != Some(&was) || field.tab_now(screen) != tab;
    // A new grid takes nothing from the file.
    let changed = changed && !(matches!(field, Field::NewGrid(_)) && now.is_some());
    if screen.screen().is_ok() && changed {
        let refused = now.map_or(Refused::Gone, |_| Refused::Changed);
        if let Some(form) = &mut root.pages.screen.form {
            form.refused = Some(refused);
        }
        return;
    }
    match write(root, &field, &draft, kind, window, cx) {
        Err(why) => {
            // The form is not drawn while the file cannot be read.
            if root.app.screen.screen().is_err() {
                root.app.screen.acts.refuse(why.clone());
            }
            if let Some(form) = &mut root.pages.screen.form {
                form.refused = Some(Refused::Words(why));
            }
        }
        Ok(added) => {
            // A new grid shows at once, and that ended the form of the old one.
            root.pages.screen.loaded().edits.remove(&field);
            close(root, cx);
            match (added, field) {
                (Some(tile), _) => arrange::focus(root, &tile, window, cx),
                (None, Field::Tab(..)) => root.place_lookup(window, cx),
                _ => {}
            }
        }
    }
}

fn write(
    root: &mut SplatRoot,
    field: &Field,
    draft: &Value,
    kind: Option<Kind>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Result<Option<TileKey>, String> {
    let screen = &mut root.app.screen;
    match (field, kind) {
        (Field::Name(grid), _) => {
            if let Value::Name(name) = draft {
                screen.rename_grid(grid, name)?;
            }
        }
        (Field::NewGrid(_), _) => {
            if let Value::Name(name) = draft {
                let id = screen.add_grid(name)?;
                if let Some(campaign) = root.app.campaigns.active_id() {
                    super::show_grid(root, campaign, &id);
                }
            }
        }
        (Field::NewSection(_) | Field::NewQuick(_), Some(kind)) => {
            let at = root.pages.screen.form.as_ref().and_then(|form| form.at);
            return placement::add(root, field.grid(), Some(kind), at, window, cx).map(Some);
        }
        (Field::AddSection(..), Some(kind)) => {
            let new = New::tab(&field.tile().ok_or("No tile.")?.tile, kind);
            tabs::put(root, field.grid(), new, window, cx)?;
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
