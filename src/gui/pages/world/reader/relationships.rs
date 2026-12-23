//! The form that makes the note that a value names, and the picker of a new member.
use super::choices::ValueChoices;
use super::{Host, SplatRoot, kit, new_place_choices, on_note, theme};
use crate::lookup::ContentIndex;
use crate::world::{self, Creation, reader::FieldCreation, reader::PickAct};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window};
use uuid::Uuid;

pub(super) fn type_menu(host: Host) -> &'static str {
    match host {
        Host::World => "world-link-type",
        Host::Lookup => "lookup-world-link-type",
    }
}

/// The note to make for the value `key` of `source`, with the place that it starts with.
pub(super) fn creation(
    root: &SplatRoot,
    host: Host,
    source: Uuid,
    key: &str,
    name: &str,
) -> Option<FieldCreation> {
    let (_, index) = super::super::world(root)?;
    let id = |place: world::SuggestedPlace| place.id(&index);
    let near = |note| world::SuggestedPlace::of(&index, note).and_then(id);
    let place = match host {
        Host::World => {
            let place = root.app.world_page.place_for_new(&index, Some(source));
            place.and_then(id)
        }
        Host::Lookup => near(source),
    };
    let mut new = FieldCreation::of(key, name, place)?;
    // A place in this note cannot hold its new place. The place that this note is in can.
    let loops = |place| world::place_loops(&index, (source, key), &new, place);
    if place.is_some_and(loops) {
        let above = index.place_of(source).map(|at| index.items[at].entry.id);
        new.place = above.and_then(near).filter(|place| !loops(*place));
    }
    Some(new)
}

/// Changes the open form of the value `key`.
fn change(root: &mut SplatRoot, host: Host, key: &str, f: impl FnOnce(&mut FieldCreation)) {
    let picker = host.reader(root).picker.as_mut();
    let picker = picker.filter(|picker| picker.key == key);
    if let Some(creation) = picker.and_then(|picker| picker.creation.as_mut()) {
        f(creation);
    }
}

pub(super) fn preview(
    host: Host,
    id: Uuid,
    key: &'static str,
    creation: &FieldCreation,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let action = kit::world_type::Action::Choose("Choose linked type");
    let choose = kit::world_type::menu_for(
        type_menu(host),
        action,
        window,
        cx,
        move |root, kind, _, _| {
            change(root, host, key, |creation| creation.kind = kind);
            kit::Answer::Took
        },
    );
    let destination = Creation::of(index, id, key, creation).made(index);
    let destination = destination.map(|(path, _)| path);
    let words = format!("{} · {}", creation.name, world::type_label(&creation.kind));
    let exclude = if key == "in" { id } else { Uuid::nil() };
    let place = kit::world_type::place(
        host.id("world-link-place"),
        kit::world_type::Place::Id(creation.place),
        index,
        new_place_choices(exclude),
        cx,
        move |root, place| change(root, host, key, |creation| creation.place = place),
    );
    let discard = kit::Button::quiet(host.id("world-link-discard"), "Discard draft");
    let discard = discard.on_click(on_note(cx, host, id, |reader, _| {
        reader.escape();
    }));
    let create = kit::Button::secondary(host.id("world-link-create"), "Create and link");
    let new = creation.clone();
    let create = create.on_click(on_note(cx, host, id, move |reader, _| {
        reader.pick(PickAct::Create(new.clone()));
    }));
    kit::v_flex()
        .gap(theme::XS)
        .py(theme::S)
        .max_w(theme::FORM_WIDTH)
        .child(
            kit::wrapping_row()
                .gap_x(theme::S)
                .child(kit::body_text(words))
                .child(choose),
        )
        .children(world::template_hint(index, &creation.kind).map(kit::secondary_text))
        .child(place)
        .child(kit::button::create_actions(discard, create, destination))
        .into_any_element()
}

pub(super) fn add_member(
    host: Host,
    guild: Uuid,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let people = ValueChoices::new("member", [guild]);
    kit::Picker::new(host.id("world-add-member"), "Add member", people, cx)
        .placeholder("Add member")
        .search_name("Find an NPC")
        .on_pick(move |root, pick, _, _| {
            let reader = host.reader(root);
            let kit::Pick::Row(person) = pick else {
                return kit::Answer::Took;
            };
            if reader.showing() != Some(guild) {
                return kit::Answer::Took;
            }
            match reader.add_member(person) {
                Ok(()) => kit::Answer::Took,
                Err(reason) => kit::Answer::Refused(reason.into()),
            }
        })
}
