//! The built-in World types and a searchable list of the campaign’s own types.
//! A form only changes a field. A direct creation previews the file and checks it first.
use super::{Button, MenuButton, MenuItem, Picker, TextField, menu, picker};
use crate::gui::{SplatRoot, icons, theme::Density};
use crate::lookup::ContentIndex;
use crate::matching::choices::ChoiceList;
use crate::world::{self, WorldType};
use gpui::{AnyElement, Context, IntoElement, Window, px};
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

/// A proposed parent may be left empty. Only an unambiguous location may be assigned.
pub enum Place<'a> {
    Id(Option<Uuid>),
    Suggested(Option<&'a world::SuggestedPlace>),
}

pub fn place(
    id: impl Into<gpui::ElementId>,
    current: Place<'_>,
    index: &ContentIndex,
    source: impl super::PickerSource<SplatRoot, Key = Uuid>,
    cx: &mut Context<SplatRoot>,
    pick: impl Fn(&mut SplatRoot, Option<Uuid>) + 'static,
) -> AnyElement {
    let picker = Picker::new(id, "Place for new note", source, cx);
    let picker = match current {
        Place::Suggested(Some(place)) if place.id(index).is_none() => {
            picker.placeholder(format!("{} · Unavailable", place.name))
        }
        Place::Suggested(place) => picker.chosen(
            place
                .map_or("Choose a place", |place| place.name.as_str())
                .to_owned(),
            place.and_then(|place| place.id(index)),
        ),
        Place::Id(id) => {
            let label = match id {
                Some(id) => index
                    .position(id)
                    .map_or_else(|| "Unavailable place".to_owned(), |at| index.shown_name(at)),
                None => "Choose a place".to_owned(),
            };
            picker.chosen(label, id)
        }
    };
    picker
        .search_name("Find a location")
        .clear("Clear place")
        .on_pick(move |root, choice, _, cx| {
            let place =
                match choice {
                    super::Pick::Row(id) => {
                        if !root.app.lookup.index().is_some_and(|index| {
                            world::SuggestedPlace::picked(&index, id).is_some()
                        }) {
                            return super::Answer::Refused("Choose a location.".into());
                        }
                        Some(id)
                    }
                    super::Pick::Clear => None,
                    super::Pick::Create(_) => return super::Answer::Took,
                };
            pick(root, place);
            cx.notify();
            super::Answer::Took
        })
        .into_any_element()
}

type PickType<V> = dyn Fn(&mut V, WorldType, &mut Window, &mut Context<V>) -> super::Answer;
type CustomTypes<V> = fn(&V) -> Option<(u64, &ChoiceList<WorldType>)>;

pub enum Action<'a> {
    Field(Box<TextField>),
    Choose(&'static str),
    Create {
        index: &'a Arc<ContentIndex>,
        name: &'a str,
        plain: bool,
    },
}

pub fn choose(
    id: &'static str,
    label: &'static str,
    window: &Window,
    cx: &mut Context<SplatRoot>,
    pick: impl Fn(&mut SplatRoot, WorldType, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> AnyElement {
    menu_for(
        id,
        Action::Choose(label),
        window,
        cx,
        move |root, kind, window, cx| {
            pick(root, kind, window, cx);
            super::Answer::Took
        },
    )
}

pub fn menu_for(
    id: &'static str,
    action: Action<'_>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
    pick: impl Fn(&mut SplatRoot, WorldType, &mut Window, &mut Context<SplatRoot>) -> super::Answer
    + 'static,
) -> AnyElement {
    with_source(
        id,
        action,
        |root| root.app.lookup.custom_types(),
        window,
        cx,
        pick,
    )
}

pub fn with_source<V: 'static>(
    id: &'static str,
    action: Action<'_>,
    read: CustomTypes<V>,
    window: &Window,
    cx: &mut Context<V>,
    pick: impl Fn(&mut V, WorldType, &mut Window, &mut Context<V>) -> super::Answer + 'static,
) -> AnyElement {
    let other = (id, 1u32);
    let label = match &action {
        Action::Field(_) => "Choose note type",
        Action::Choose(label) => *label,
        Action::Create { .. } => "Create by type",
    };
    if menu::is_open(&other.into(), window, cx) {
        let mut source = picker::Indexed::new(read);
        if let Action::Create { index, name, .. } = &action {
            let index = Arc::clone(index);
            let name = name.to_string();
            source = source.preview(move |words| {
                let kind = WorldType::from_words(words);
                let path = world::new_entry_path(Some(&index), &name, &kind);
                let detail = world::entry_path_problem(&index, &path).unwrap_or_else(|| {
                    match world::template_hint(&index, &kind) {
                        Some(template) => format!("{path} · {template}"),
                        None => path,
                    }
                });
                picker::Detail::Words(detail.into())
            });
        }
        return Picker::new(other, label, source, cx)
            .chosen("Another type", None)
            .search_name("Find or enter a type")
            .width(px(136.))
            .choices_width(crate::gui::theme::FORM_WIDTH)
            .create("Use")
            .on_pick(move |root, choice, window, cx| {
                let kind = match choice {
                    super::Pick::Row(kind) => kind,
                    super::Pick::Create(words) => WorldType::from_words(&words),
                    super::Pick::Clear => return super::Answer::Took,
                };
                let answer = pick(root, kind, window, cx);
                cx.notify();
                answer
            })
            .into_any_element();
    }
    let trigger = if matches!(&action, Action::Field(_)) {
        Button::quiet((id, 0u32), "").icon(icons::DOWN).name(label)
    } else {
        Button::quiet((id, 0u32), label)
            .icon_after(icons::DOWN)
            .name(label)
    };
    let mut menu = MenuButton::new(id, trigger.density(Density::Read));
    if !menu::is_open(&id.into(), window, cx) {
        if let Action::Field(field) = action {
            menu = menu.in_field(*field);
        }
        return menu.into_any_element();
    }
    let pick: Rc<PickType<V>> = Rc::new(pick);
    let item = |kind: WorldType, title: &str, description: &'static str, command: &'static str| {
        let mut item = MenuItem::new(title.to_owned());
        if let Action::Create { index, name, .. } = &action {
            let path = world::new_entry_path(Some(index), name, &kind);
            let folder = path
                .rsplit_once('/')
                .map_or("Campaign", |(folder, _)| folder);
            let mut detail = format!("{description} · {folder}/");
            if world::uses_template(index, &kind)
                && let Some(template) = world::template_hint(index, &kind)
            {
                detail.push_str(&format!(" · {template}"));
            }
            item = item
                .accessible_name(command)
                .detail(detail)
                .blocked(world::entry_path_problem(index, &path));
        } else {
            item = item.detail(description);
        }
        let pick = pick.clone();
        item.on_click(cx.listener(move |root, _, window, cx| {
            pick(root, kind.clone(), window, cx);
            cx.notify();
        }))
    };
    if matches!(
        action,
        Action::Create { plain: true, .. } | Action::Field(_)
    ) {
        menu = menu.item(item(
            WorldType::NONE,
            "Plain note",
            if matches!(action, Action::Create { .. }) {
                "No type or place"
            } else {
                "No type"
            },
            "Create note",
        ));
    }
    for entry in world::BUILTINS {
        menu = menu.item(item(
            entry.kind(),
            &world::type_label(&entry.kind()),
            entry.description,
            entry.command,
        ));
    }
    menu = menu.item(
        MenuItem::new("Another type…")
            .rule_before()
            .detail("Find or enter a type")
            .on_click(move |_, window, cx| picker::open(other, window, cx)),
    );
    if let Action::Field(field) = action {
        menu = menu.in_field(*field);
    }
    menu.into_any_element()
}
