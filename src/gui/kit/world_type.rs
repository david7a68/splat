use super::{Button, MenuButton, MenuItem, Picker, TextField, menu, picker};
use crate::gui::{SplatRoot, icons, theme::Density};
use crate::lookup::ContentIndex;
use crate::world::{self, WorldType};
use gpui::{AnyElement, Context, IntoElement, Window, px};
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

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
    let name = |id| {
        let at = index.position(id);
        at.map_or_else(|| "Unavailable place".to_owned(), |at| index.shown_name(at))
    };
    let (words, chosen) = match current {
        Place::Suggested(None) | Place::Id(None) => ("Choose a place".to_owned(), None),
        Place::Suggested(Some(place)) => (place.name.clone(), place.id(index)),
        Place::Id(Some(id)) => (name(id), Some(id)),
    };
    let set = !matches!(current, Place::Suggested(None) | Place::Id(None));
    let picker = Picker::new(id, "Place for new note", source, cx);
    let picker = match current {
        Place::Suggested(Some(_)) if chosen.is_none() => {
            picker.placeholder(format!("{words} · Unavailable"))
        }
        _ => picker.chosen(words, chosen),
    };
    picker
        .search_name("Find a location")
        .removal(set.then_some("Clear place"))
        .on_pick(move |root, choice, _, cx| {
            let index = root.app.lookup.index();
            let place = match choice {
                super::Pick::Row(id) => index
                    .and_then(|index| world::SuggestedPlace::picked(&index, id))
                    .map(|_| id),
                super::Pick::Clear => None,
                super::Pick::Create(_) => return super::Answer::Took,
            };
            if place.is_none() && matches!(choice, super::Pick::Row(_)) {
                return super::Answer::Refused("Choose a location.".into());
            }
            pick(root, place);
            cx.notify();
            super::Answer::Took
        })
        .into_any_element()
}

type PickType =
    dyn Fn(&mut SplatRoot, WorldType, &mut Window, &mut Context<SplatRoot>) -> super::Answer;

pub enum Action<'a> {
    Field(Box<TextField>),
    Choose(&'static str),
    /// The type of a note, which a press changes: its words, and the name of the act.
    Change(String, &'static str),
    Create {
        index: &'a Arc<ContentIndex>,
        name: &'a str,
        plain: bool,
    },
}

pub fn menu_for(
    id: &'static str,
    action: Action<'_>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
    pick: impl Fn(&mut SplatRoot, WorldType, &mut Window, &mut Context<SplatRoot>) -> super::Answer
    + 'static,
) -> AnyElement {
    let other = (id, 1u32);
    let label = match &action {
        Action::Field(_) => "Choose note type",
        Action::Choose(label) | Action::Change(_, label) => *label,
        Action::Create { .. } => "Create by type",
    };
    if menu::is_open(&other.into(), window, cx) {
        let mut source = picker::Indexed::new(|root: &SplatRoot| root.app.lookup.custom_types())
            .unusable(|words| WorldType::from_words(words).problem());
        if let Action::Create { index, name, .. } = &action {
            let index = Arc::clone(index);
            let name = name.to_string();
            source = source.preview(move |words| {
                let kind = WorldType::from_words(words);
                let detail =
                    world::destination(&index, &name, &kind).map(
                        |path| match world::template_hint(&index, &kind) {
                            Some(template) => format!("{path} · {template}"),
                            None => path,
                        },
                    );
                picker::Detail::Words(detail.unwrap_or_else(|why| why).into())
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
    let trigger = match &action {
        Action::Field(_) => Button::quiet((id, 0u32), "").icon(icons::DOWN),
        Action::Change(words, _) => {
            Button::value((id, 0u32), words.clone()).icon_after(icons::DOWN)
        }
        _ => Button::quiet((id, 0u32), label).icon_after(icons::DOWN),
    };
    let menu = MenuButton::new(id, trigger.name(label).density(Density::Read));
    let mut menu = if menu::is_open(&id.into(), window, cx) {
        with_types(menu, &action, other, cx, Rc::new(pick))
    } else {
        menu
    };
    if let Action::Field(field) = action {
        menu = menu.in_field(*field);
    }
    menu.into_any_element()
}

fn with_types(
    mut menu: MenuButton,
    action: &Action<'_>,
    other: (&'static str, u32),
    cx: &mut Context<SplatRoot>,
    pick: Rc<PickType>,
) -> MenuButton {
    let item = |kind: WorldType, title: &str, description: &'static str, command: &'static str| {
        let mut item = MenuItem::new(title.to_owned());
        if let Action::Create { index, name, .. } = action {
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
        let pick = Rc::clone(&pick);
        item.on_click(cx.listener(move |root, _, window, cx| {
            pick(root, kind.clone(), window, cx);
            cx.notify();
        }))
    };
    let plain = match action {
        Action::Create { plain: true, .. } => Some("No type or place"),
        Action::Field(_) => Some("No type"),
        _ => None,
    };
    if let Some(words) = plain {
        menu = menu.item(item(WorldType::NONE, "Plain note", words, "Create note"));
    }
    for entry in world::BUILTINS {
        menu = menu.item(item(
            entry.kind(),
            &world::type_label(&entry.kind()),
            entry.description,
            entry.command,
        ));
    }
    let another = MenuItem::new("Another type…").rule_before();
    let another = another.detail("Find or enter a type");
    menu.item(another.on_click(move |_, window, cx| picker::open(other, window, cx)))
}
