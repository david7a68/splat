//! Relationship actions shared by World and Lookup.
use super::{Host, PickAct, SplatRoot, ValueChoices, kit, on_item, place_choices, theme};
use crate::lookup::ContentIndex;
use crate::world::{self, model::FieldCreation};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window};
use uuid::Uuid;

pub(super) fn type_menu(host: Host) -> &'static str {
    match host {
        Host::World => "world-link-type",
        Host::Lookup => "lookup-world-link-type",
    }
}

/// An explicit World scope applies only in World. Lookup starts from the
/// note it shows. A new parent must never be a child of its own source.
pub(super) fn parent(
    root: &SplatRoot,
    host: Host,
    source: Uuid,
    key: &str,
    index: &ContentIndex,
) -> Option<Uuid> {
    let place = match host {
        Host::World => root.app.world_page.place_for_new(index, Some(source)),
        Host::Lookup => world::SuggestedPlace::of(index, source),
    }?
    .id(index)?;
    if key == "in" && place == source {
        return Some(index.items[index.place_of(source)?].entry.id);
    }
    Some(place)
}

/// Only an explicit Create writes. Choosing a type, changing the proposed
/// parent or discarding leaves the field and the target folder untouched.
pub(super) fn preview(
    host: Host,
    id: Uuid,
    key: &'static str,
    creation: &FieldCreation,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let change = kit::world_type::choose(
        type_menu(host),
        "Choose linked type",
        window,
        cx,
        move |root, kind, _, _| {
            if let Some(creation) = host.reader(root).field_creation_mut(id, key) {
                creation.kind = kind;
            }
        },
    );
    let path = world::new_entry_path(Some(index), &creation.name, &creation.kind);
    let destination = world::entry_path_problem(index, &path).map_or(Ok(path), Err);
    let mut form = kit::v_flex()
        .gap(theme::XS)
        .py(theme::S)
        .max_w(theme::FORM_WIDTH)
        .child(
            kit::wrapping_row()
                .gap_x(theme::S)
                .child(kit::body_text(format!(
                    "{} · {}",
                    creation.name,
                    world::type_label(&creation.kind)
                )))
                .child(change),
        )
        .children(world::template_hint(index, &creation.kind).map(kit::secondary_text));
    let exclude = if key == "in" { id } else { Uuid::nil() };
    form = form.child(kit::world_type::place(
        host.id("world-link-place"),
        kit::world_type::Place::Id(creation.place),
        index,
        place_choices(exclude),
        cx,
        move |root, place| {
            if let Some(creation) = host.reader(root).field_creation_mut(id, key) {
                creation.place = place;
            }
        },
    ));
    let expected = creation.clone();
    let discard = kit::Button::quiet(host.id("world-link-discard"), "Discard draft").on_click(
        on_item(cx, host, id, move |reader, _, _, campaign| {
            reader.discard_creation(campaign.id, id, key, &expected);
            None
        }),
    );
    let expected = creation.clone();
    let create = kit::Button::secondary(host.id("world-link-create"), "Create and link").on_click(
        on_item(cx, host, id, move |reader, item, index, campaign| {
            if !world::edit::editable(item, index)
                || reader.field_creation_mut(id, key).as_deref() != Some(&expected)
            {
                return None;
            }
            reader.pick_and_change(PickAct::CreateChosen, item, index, campaign)
        }),
    );
    form.child(kit::button::create_actions(discard, create, destination))
        .into_any_element()
}

pub(super) fn add_member(host: Host, guild: Uuid, cx: &mut Context<SplatRoot>) -> AnyElement {
    kit::Picker::new(
        host.id("world-add-member"),
        "Add member",
        ValueChoices {
            key: "member",
            leave_out: vec![guild],
        },
        cx,
    )
    .placeholder("Add member")
    .search_name("Find an NPC")
    .on_pick(move |root, pick, _, _| {
        let kit::Pick::Row(person) = pick else {
            return kit::Answer::Took;
        };
        let Some((campaign, index)) = super::super::world(root) else {
            return kit::Answer::Took;
        };
        if root.app.world_page.reader.editing(person, &campaign)
            || root.app.lookup.reader.editing(person, &campaign)
        {
            return kit::Answer::Refused(
                world::model::FINISH_FIELD_EDIT.as_str().to_owned().into(),
            );
        }
        match host
            .reader(root)
            .add_member(guild, person, &index, &campaign)
        {
            Ok(nav) => {
                host.take_nav(root, nav, &index);
                kit::Answer::Took
            }
            Err(reason) => kit::Answer::Refused(reason.into()),
        }
    })
    .into_any_element()
}
