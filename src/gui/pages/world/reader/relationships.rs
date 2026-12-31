//! The relationships of a note, the form that makes the note that a value names, and the picker of
//! a new member.
use super::choices::ValueChoices;
use super::values::{NOT_FOUND, SEVERAL, link_key, link_suffix};
use super::{Host, SplatRoot, kit, link_press, new_place_choices, on_note, theme};
use crate::gui::icons;
use crate::gui::pages::world::Handler;
use crate::lookup::{ContentIndex, card::Destination};
use crate::world::{self, Creation, FieldCreation, Part};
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
    let kind = world::field_creation(key)?.kind();
    let place = match host {
        // The note leaves its old place, so the new one stands beside that place, not in it.
        _ if key == "in" => {
            let old = index.place_of(source).map(|at| index.items[at].entry.id);
            let above = old.and_then(|old| index.place_of(old));
            above.and_then(|at| near(index.items[at].entry.id))
        }
        Host::World => {
            let world = &root.app.world_page;
            world
                .place_for_new(&index, &kind, Some(source))
                .and_then(id)
        }
        Host::Lookup => near(source).filter(|_| world::SuggestedPlace::suits(&kind)),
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
            host.reader(root)
                .edit_link(id, |creation| creation.kind = kind);
            kit::Answer::Took
        },
    );
    let destination = Creation::of(index, id, key, creation).made();
    let destination = destination.map(|(path, _)| path);
    let words = format!("{} · {}", creation.name, world::type_label(&creation.kind));
    let exclude = if key == "in" { id } else { Uuid::nil() };
    let place = kit::world_type::place(
        host.id("world-link-place"),
        kit::world_type::Place::Id(creation.place),
        index,
        new_place_choices(exclude),
        cx,
        move |root, place| {
            host.reader(root)
                .edit_link(id, |creation| creation.place = place)
        },
    );
    let discard = kit::Button::quiet(host.id("world-link-discard"), "Discard draft");
    let discard = discard.on_click(on_note(cx, host, id, move |reader, _| {
        reader.discard_waiting(id, Part::Link);
    }));
    let create = kit::Button::secondary(host.id("world-link-create"), "Create and link");
    let create = create.on_click(on_note(cx, host, id, move |reader, _| {
        reader.create_link(id);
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

/// The relationships in one line: each has its word and a link to its note.
pub(super) fn links(
    ids: &dyn Fn(gpui::ElementId) -> gpui::ElementId,
    all: Vec<world::Related>,
    index: &ContentIndex,
    open: &mut dyn FnMut(Destination) -> Handler<gpui::ClickEvent>,
) -> gpui::Div {
    use theme::Type::Body;
    let c = theme::colors();
    let words = |color, words: String| kit::text(Body, color, words).min_w_0();
    let last = all.len().saturating_sub(1);
    let mut seen = Default::default();
    let links = all.into_iter().enumerate().map(|(n, one)| {
        // A comma keeps two relationships apart.
        let end = if n == last { "" } else { "," };
        let row = kit::wrapping_row().min_w_0().gap_x(theme::XS);
        let row = row.children((!one.word.is_empty()).then(|| words(c.text, one.word)));
        let found = one.to.map(|at| index.object_at(at, None));
        let Some(to) = found.or(one.several) else {
            let lost = (!one.name.is_empty()).then(|| {
                let name = format!("{} {}{}{end}", icons::WARN, one.name, NOT_FOUND);
                link_suffix(words(c.result.warning, name), end)
            });
            return row.children(lost);
        };
        let id = one.to.map(|at| index.items[at].entry.id.to_string());
        let id = id.unwrap_or_else(|| one.name.clone());
        let id = ids(link_key(&mut seen, format!("world-related-{id}")));
        let link = kit::Link::object(id, one.name, Some(to.clone()));
        let link = link.wrap().on_click(open(to));
        if let Some(at) = one.to {
            return row.child(super::values::named_link(link, &index.items[at], end));
        }
        let many = link_suffix(words(c.result.warning, format!("{SEVERAL}{end}")), end);
        row.child(kit::h_flex().min_w_0().child(link).child(many))
    });
    let row = kit::wrapping_row().min_w_0().gap_x(theme::S);
    row.children(links.collect::<Vec<_>>())
}

/// The relationships with the menu that adds one, takes one out or opens their text.
pub(super) fn shown(
    host: Host,
    id: Uuid,
    all: Vec<world::Related>,
    index: &ContentIndex,
    (button, as_text): (
        kit::Button,
        impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let menu = kit::MenuButton::new(host.id("world-relationships"), button);
    let add = on_note(cx, host, id, |reader, _| reader.press_relate());
    let mut menu = menu
        .item(kit::MenuItem::new("Add relationship…").on_click(add))
        .item(kit::MenuItem::new(super::values::AS_TEXT).on_click(as_text));
    for (n, one) in all.iter().enumerate() {
        let held = one.held.clone();
        let remove = on_note(cx, host, id, move |reader, _| reader.unrelate(&held));
        let item = kit::MenuItem::keyed(
            format!("remove-{}", one.held),
            format!("Remove {}", one.title()),
        );
        let item = if n == 0 { item.rule_before() } else { item };
        menu = menu.item(item.removal().on_click(remove));
    }
    let open = &mut link_press(host, cx);
    let links = links(&|part| host.id(part), all, index, open);
    let value = kit::h_flex().min_w_0().child(links);
    value.child(menu).into_any_element()
}

/// The form of a new relationship: the DM types the word and chooses the note.
pub(super) fn form(
    root: &mut SplatRoot,
    host: Host,
    id: Uuid,
    index: &ContentIndex,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let reader = host.reader(root);
    let relating = reader.relating.as_mut().filter(|form| form.note == id)?;
    let focus = std::mem::take(&mut relating.focus);
    let filter = relating.word.clone();
    let word = kit::TextField::new(host.id("world-relate-word"), filter.clone())
        .name("Relationship")
        .placeholder("E.g. Mentor of")
        .focus(focus)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            let form = host.reader(root).relating.as_mut();
            if let Some(form) = form.filter(|form| form.note == id) {
                words.clone_into(&mut form.word);
            }
        }))
        .on_enter(move |window: &mut Window, cx: &mut gpui::App| {
            kit::picker::open(host.id("world-relate-note"), window, cx);
        });
    let word = super::suggestions::Target::RelationshipName.render(
        (host, id),
        index,
        ("Relationship", filter),
        word,
        window,
        cx,
    );
    let word = gpui::div().w(theme::XXL * 5.0).child(word);
    let notes = ValueChoices::new("relationships", [id]);
    let notes = kit::Picker::new(host.id("world-relate-note"), "Choose a note", notes, cx)
        .placeholder("Choose a note")
        .search_name("Find a related note")
        .on_pick(move |root, pick, _, cx| {
            let Some((_, index)) = super::super::world(root) else {
                return kit::Answer::Took;
            };
            let kit::Pick::Row(to) = pick else {
                return kit::Answer::Took;
            };
            let reader = host.reader(root);
            let to = index.position(to).filter(|_| reader.showing() == Some(id));
            let Some(to) = to else {
                return kit::Answer::Took;
            };
            if let Err(why) = reader.relate(to) {
                return kit::Answer::Refused(why.into());
            }
            host.settle(root, &index);
            cx.notify();
            kit::Answer::Took
        });
    let close = |reader: &mut world::reader::Reader, _: &ContentIndex| reader.relating = None;
    let leave = on_note::<()>(cx, host, id, close);
    let cancel = kit::Button::quiet(host.id("world-relate-cancel"), "Cancel")
        .density(theme::Density::Read)
        .on_click(on_note(cx, host, id, close));
    let row = kit::wrapping_row()
        .gap(theme::S)
        .child(word)
        .child(notes)
        .child(cancel);
    let form = kit::pane_step::form(Default::default(), move |window, cx| leave(&(), window, cx));
    Some(form.pt(theme::S).child(row).into_any_element())
}
