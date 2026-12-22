//! The values of a note: what they say, their fields and pickers, and the form that adds the
//! note to a fight.
use super::choices::{NEEDS_TYPE, ValueChoices};
use super::{Host, Item, SplatRoot, go, on_note, relationships};
use crate::gui::pages::world::{on_key, on_words, world};
use crate::gui::{icons, kit, theme};
use crate::lookup::ContentIndex;
use crate::requests::Ask;
use crate::world::reader::{Adding, FieldState, PickAct, ValueRow, ValueShown};
use crate::world::{InlineField, WorldType, edit, is_link_list, stories, world_type};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div,
    prelude::*, px,
};
use uuid::Uuid;

const LABEL_COLUMN: Pixels = px(104.0);
const VALUE_COLUMN: Pixels = px(240.0);

fn change_id(host: Host, key: &str) -> gpui::ElementId {
    host.id(format!("world-change-{key}"))
}

fn value_label(label: &str) -> gpui::Div {
    let label = match label {
        "Disposition toward party" => "Disposition",
        _ => label,
    };
    div()
        .w(LABEL_COLUMN)
        .pr(theme::S)
        .flex_none()
        .child(kit::secondary_text(label.to_owned()))
}

fn value_row(
    label: &str,
    value: AnyElement,
    width: Pixels,
    change: Option<AnyElement>,
) -> gpui::Div {
    let value = div().w(width).min_w_0().flex_shrink(1.0).child(value);
    let change = change.map(|change| div().flex_none().pl(theme::L).child(change));
    kit::wrapping_row()
        .pl(theme::XS)
        .min_h(theme::Density::Scan.row())
        .child(value_label(label))
        .child(
            kit::flex_row()
                .items_center()
                .min_w_0()
                .max_w_full()
                .child(value)
                .children(change),
        )
}

pub(super) fn values(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    rows: Vec<ValueRow>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let kind = world_type(&item.entry);
    let writable = edit::editable(item, index);
    let picker = host.reader(root).picker.as_ref();
    let (picking, creating) = match picker {
        Some(picker) => (Some(picker.key), picker.creation.is_some()),
        None => (None, false),
    };
    let place = rows.iter().find_map(|row| match row.value {
        ValueShown::Link(at, _) if Some(row.key) == picking => Some(at),
        _ => None,
    });
    let (mut width, mut several) = (px(0.), false);
    let rows = rows.into_iter().map(|row| {
        let unset = row.value == ValueShown::NotSet;
        several |= matches!(row.value, ValueShown::PlaceChoices(_));
        let (own, value) = display(host, item, row.key, row.value, index, window, cx);
        width = width.max(own);
        (row.key, row.label, row.blocked, unset, value)
    });
    let rows = rows.collect::<Vec<_>>();
    let width = width.min(VALUE_COLUMN) + px(1.0);
    let mut column = kit::v_flex().pt(theme::S).max_w(theme::READER_MEASURE);
    if creating {
        column = column.on_action(cx.listener(
            move |root: &mut SplatRoot, _: &crate::gui::Dismiss, window, cx| {
                let typing = root.modal_open(window, cx) || kit::field::typing(window);
                if typing || !host.reader(root).escape() {
                    cx.propagate();
                } else {
                    cx.notify();
                }
            },
        ));
    }
    let (mut quick, mut fields, mut picker_last) = (Vec::new(), Vec::new(), false);
    for (key, label, blocked, unset, value) in rows {
        let field = InlineField::of_key(key);
        if let Some(field) = field
            && host.reader(root).field(field).is_some()
        {
            column = column.child(inline_field(root, host, item, field, window, cx));
            continue;
        }
        let change = |cx: &mut Context<SplatRoot>| {
            on_note::<gpui::ClickEvent>(cx, host, id, move |reader, _| reader.press_change(key))
        };
        let menu = field.filter(|field| match field {
            InlineField::Status => stories::is_story(item),
            field => *field == InlineField::Visibility,
        });
        let press = |button: kit::Button, cx: &mut Context<SplatRoot>| match menu {
            Some(field) if blocked.is_none() => {
                usual_words(host, item, field, button, cx).into_any_element()
            }
            _ => {
                let button = button.blocked(blocked.clone());
                button.on_click(change(cx)).into_any_element()
            }
        };
        let here = match key {
            "status" | "when" | "until" | "creature" => true,
            "home" | "part_of" => kind == WorldType::NPC,
            "in" => kind != WorldType::STORYLINE,
            _ => false,
        };
        // A value from Add field has its row while its menu is open.
        let opened = |field| kit::menu::is_open(&usual_id(host, field), window, cx);
        let opened = !here && menu.is_some_and(opened);
        if writable && unset && !opened && !(creating && picking == Some(key)) {
            picker_last |= picking == Some(key);
            if here {
                let action = if key == "part_of" { "Group" } else { label };
                let button = kit::Button::quiet(change_id(host, key), action)
                    .name(format!("Change {label}"))
                    .icon(icons::ADD)
                    .density(theme::Density::Read);
                quick.push(press(button, cx));
            } else {
                let item = kit::MenuItem::new(label).blocked(blocked);
                fields.push(match menu {
                    Some(field) => item.on_click(move |_, window, cx| {
                        kit::menu::open_popup(usual_id(host, field), window, cx);
                    }),
                    None => item.on_click(change(cx)),
                });
            }
            continue;
        }
        let button =
            kit::Button::quiet(change_id(host, key), "Change").name(format!("Change {label}"));
        let button = writable.then(|| press(button, cx));
        column = column.child(value_row(label, value, width, button));
        if key == "in" && several {
            column = column.child(place_chooser(host, id, index, width, cx));
        }
        if picking == Some(key) {
            column = column.child(picker_of(root, host, item, index, place, window, cx));
        }
    }
    let edit = on_note(cx, host, id, |reader, _| reader.edit_text_fields());
    if !fields.is_empty() {
        let button = kit::Button::quiet(host.id("world-add-field"), "Add field")
            .icon(icons::DOWN)
            .density(theme::Density::Read);
        let mut menu = kit::MenuButton::new(host.id("world-fields"), button)
            .item(kit::MenuItem::new("Edit text fields").on_click(edit));
        for (at, field) in fields.into_iter().enumerate() {
            menu = menu.item(if at == 0 { field.rule_before() } else { field });
        }
        quick.push(menu.into_any_element());
    } else if writable && host.reader(root).open_fields().next().is_none() {
        let button = kit::Button::quiet(host.id("world-edit-fields"), "Edit text fields")
            .density(theme::Density::Read);
        quick.push(button.on_click(edit).into_any_element());
    }
    if !quick.is_empty() {
        column = column.child(kit::wrapping_row().gap_x(theme::XS).children(quick));
    }
    if picker_last {
        column = column.child(picker_of(root, host, item, index, None, window, cx));
    }
    if crate::world::fights(&item.entry) {
        let reader = host.reader(root);
        if let Some((arrival, initiative)) = reader.in_run.get(&id).copied() {
            let initiative = initiative.map_or("unknown".to_owned(), |n| n.to_string());
            let words = format!("In the run · initiative {initiative}");
            let status = kit::Status::new(icons::RUN, words, theme::colors().accent);
            let link = kit::status_link(host.id("world-in-run"), status);
            column = column.child(link.on_click(kit::clicked(cx, move |root| {
                host.reader(root).asks.push(Ask::Arrival(arrival));
            })));
        } else if let Some(form) = reader.join_form(id).cloned() {
            column = column.child(join_form(root, host, item, index, form, cx));
        }
    }
    column.into_any_element()
}

fn usual_id(host: Host, field: InlineField) -> gpui::ElementId {
    host.id(("world-usual", field as u64))
}

/// The usual words of a field in a menu, with the field itself for others.
fn usual_words(
    host: Host,
    item: &Item,
    field: InlineField,
    button: kit::Button,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let (id, now) = (item.entry.id, field.read(&item.entry));
    let button = button.icon(icons::DOWN);
    let mut menu = kit::MenuButton::new(usual_id(host, field), button);
    let story = field == InlineField::Status;
    let words = match story {
        true => &stories::STAGES[..],
        false => crate::world::VISIBILITY,
    };
    for &word in words {
        let same = now.eq_ignore_ascii_case(word);
        let choose = on_note(cx, host, id, move |reader, _| {
            if same {
                return;
            }
            reader.press_change(field.key());
            if !reader.field_unsaved(field) {
                match story {
                    true => reader.set_field_text(field, &word.to_lowercase()),
                    false => reader.set_field_text(field, word),
                }
                reader.save_field(field);
            }
        });
        menu = menu.item(kit::MenuItem::new(word).checked(same).on_click(choose));
    }
    let other = on_note(cx, host, id, move |reader, _| {
        reader.press_change(field.key())
    });
    menu.item(kit::MenuItem::new("Other…").on_click(other))
}

/// A value as the reader draws it, with its width.
fn display(
    host: Host,
    item: &Item,
    key: &'static str,
    value: ValueShown,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (Pixels, AnyElement) {
    use theme::Type::{Body, Small};
    let c = theme::colors();
    let id = item.entry.id;
    let words = |ty, color, text: String| {
        let width = kit::measure::width(window, ty, &text);
        (width, kit::text(ty, color, text).into_any_element())
    };
    let mut object = |key, name, at: usize| {
        let to = index.items[at].entry.id;
        let link = kit::Link::object(host.id(key), name, index.destination_of(to))
            .wrap()
            .on_click(on_note(cx, host, id, go(to)));
        (link.width(window), link.into_any_element())
    };
    match value {
        ValueShown::Link(at, name) => object((key, at), name, at),
        ValueShown::PlaceChoices(text) => {
            words(Body, c.result.warning, format!("{} {text}", icons::WARN))
        }
        ValueShown::Missing(name) => missing(&name, window),
        ValueShown::NotSet => words(Small, c.muted, "not set".into()),
        ValueShown::NotRead => words(Small, c.result.warning, "not read".into()),
        ValueShown::Words(text) if key == "image" => {
            let target = crate::world::image_target(&item.entry).unwrap_or(&text);
            match index.image(target) {
                crate::world::ImageFound::Found(path) => {
                    let size = theme::XXL * 3.0;
                    let width = kit::measure::width(window, Small, target).max(size);
                    let preview = host.id(format!("world-image-{id}"));
                    let (path, name) = (path.to_owned(), target.to_owned());
                    let preview = kit::markdown::image_preview(preview, path, name.clone(), size);
                    let column = kit::v_flex().gap(theme::XS).child(preview);
                    (
                        width,
                        column.child(kit::secondary_text(name)).into_any_element(),
                    )
                }
                found => {
                    let text = crate::world::image_words(&found, target, str::to_owned);
                    words(Small, c.result.warning, text)
                }
            }
        }
        ValueShown::Words(text) => words(Body, c.text, text),
        ValueShown::Groups(groups) => {
            let mut width = px(0.);
            let mut row = kit::wrapping_row().gap_x(theme::S);
            for (n, (name, target)) in groups.into_iter().enumerate() {
                let (own, value) = match target {
                    Some(at) => object((key, n), name, at),
                    None => missing(&name, window),
                };
                width = width.max(own);
                row = row.child(value);
            }
            (width, row.into_any_element())
        }
    }
}

fn missing(name: &str, window: &Window) -> (Pixels, AnyElement) {
    let color = theme::colors().result.warning;
    let mut width = px(0.);
    let mut part = |ty, words: String| {
        width += kit::measure::width(window, ty, &words);
        kit::text(ty, color, words)
    };
    let name = part(theme::Type::Body, format!("{} {name}", icons::WARN));
    let words = part(theme::Type::Small, " · Not found".into());
    let row = kit::flex_row()
        .flex_wrap()
        .items_baseline()
        .child(name.min_w_0().max_w_full())
        .child(words);
    (width, row.into_any_element())
}

/// The notes that a place's name can mean, with a button that writes the whole path.
fn place_chooser(
    host: Host,
    id: Uuid,
    index: &ContentIndex,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let words = format!("{} Choose one.", crate::lookup::card::LINK_MANY);
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .flex_1()
        .min_w(width)
        .child(kit::secondary_text(words));
    for at in index.place_choices(id) {
        let entry = &index.items[at].entry;
        let (path, to) = (entry.path.clone(), entry.id);
        let link = host.id(("world-place-file", at));
        let link = kit::Link::object(link, path.clone(), index.destination_of(to))
            .wrap()
            .on_click(on_note(cx, host, id, go(to)));
        let choose = host.id(("world-place-use", at));
        let choose = kit::Button::secondary(choose, "Always use this one")
            .density(theme::Density::Read)
            .name(format!("Always use {path}"))
            .on_click(on_note(cx, host, id, move |reader, index| {
                if let Some(at) = index.position(to) {
                    reader.choose_place(at);
                }
            }));
        column = column.child(
            kit::wrapping_row()
                .gap_x(theme::L)
                .child(div().min_w(width).max_w_full().child(link))
                .child(choose),
        );
    }
    kit::wrapping_row()
        .pl(theme::XS)
        .child(div().w(LABEL_COLUMN))
        .child(column)
}

fn picker_of(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    now: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let reader = host.reader(root);
    let Some(picker) = &mut reader.picker else {
        return div().into_any_element();
    };
    let key = picker.key;
    if let Some(creation) = &picker.creation {
        return relationships::preview(host, id, key, creation, index, window, cx);
    }
    let list = is_link_list(key);
    let picker_id = host.id(format!("world-picker-{key}"));
    if std::mem::take(&mut picker.focus) {
        kit::picker::open(picker_id.clone(), window, cx);
    } else if !list && !kit::menu::is_open(&picker_id, window, cx) {
        reader.escape();
        window.refresh();
        return div().into_any_element();
    }
    let links = match crate::world::linked_value(item, index, key) {
        ValueShown::Groups(links) => links,
        _ => Vec::new(),
    };
    let linked = links.iter().filter_map(|(_, at)| *at);
    let chosen = linked.clone().next().or(now);
    let linked = linked.map(|at| index.items[at].entry.id);
    let leave_out = std::iter::once(id).chain(linked).collect();
    let label = crate::world::field_label(key, item);
    let (trigger, placeholder, search) = match key {
        "in" => ("Place", "Choose a place", "Find a location"),
        "home" => ("Home base", "Choose a home base", "Find a home base"),
        "part_of" => ("Add to a group", "Add to a group", "Find a group"),
        "creature" => ("Stat block", "Choose a stat block", "Find a stat block"),
        "connected_locations" | "territory" | "relevant_locations" => {
            (label, label, "Find a location")
        }
        _ => (label, label, "Find a note"),
    };
    let choices = ValueChoices { key, leave_out };
    let mut part = kit::Picker::new(picker_id, trigger, choices, cx)
        .search_name(search)
        .placeholder(placeholder)
        .clear("Clear value");
    if let Some(at) = chosen {
        let entry = &index.items[at].entry;
        let words = match list {
            true => placeholder.to_owned(),
            false => entry.name.clone(),
        };
        part = part.chosen(words, Some(entry.id));
    }
    if let Some(definition) = crate::world::field_creation(key) {
        let by_type = move |root: &mut SplatRoot,
                            words: &str,
                            window: &mut Window,
                            cx: &mut Context<SplatRoot>| {
            let new = relationships::creation(root, host, id, key, words);
            if let Some(picker) = &mut host.reader(root).picker {
                picker.creation = new;
                kit::menu::open_popup(relationships::type_menu(host), window, cx);
            }
        };
        let command = part.create(definition.command);
        part = command.create_alternate("Create by type…", by_type);
    }
    let part = part.on_pick(move |root, pick, _, cx| {
        let Some((_, index)) = world(root) else {
            return kit::Answer::Took;
        };
        let act = match pick {
            kit::Pick::Row(to) => match index.position(to) {
                Some(to) if key != "creature" && index.items[to].entry.kind != "world" => {
                    return kit::Answer::Refused(NEEDS_TYPE.into());
                }
                Some(to) => PickAct::Match(to),
                None => return kit::Answer::Took,
            },
            kit::Pick::Clear => PickAct::Clear,
            kit::Pick::Create(words) => {
                match relationships::creation(root, host, id, key, &words) {
                    Some(new) => PickAct::Create(new),
                    None => return kit::Answer::Took,
                }
            }
        };
        let reader = host.reader(root);
        let open = reader.picker.as_ref().is_some_and(|open| open.key == key);
        if !open || reader.showing() != Some(id) {
            return kit::Answer::Took;
        }
        reader.pick(act);
        if reader.picker.is_some()
            && let Some(error) = reader.acts.take_refusal()
        {
            return kit::Answer::Refused(error.into());
        }
        host.settle(root, &index);
        cx.notify();
        kit::Answer::Took
    });
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .py(theme::S)
        .max_w(theme::FORM_WIDTH)
        .child(part);
    if list {
        let seen = crate::world::link_values(&item.entry, key);
        let removes = links.into_iter().enumerate().map(|(at, (name, _))| {
            let seen = seen.to_vec();
            let remove = on_note(cx, host, id, move |reader, _| {
                reader.pick(PickAct::Remove(at, seen.clone()));
            });
            let name = format!("Remove {name}");
            let button = kit::Button::quiet(host.id(("world-pick-remove", at)), name);
            kit::button::line([button.on_click(remove)])
        });
        column = column.children(removes.collect::<Vec<_>>());
        let cancel = kit::Button::quiet(host.id("world-pick-cancel"), "Cancel");
        let cancel = cancel.on_click(on_note(cx, host, id, |reader, _| {
            reader.escape();
        }));
        column = column.child(kit::button::line([cancel]));
    }
    column.into_any_element()
}

/// The open words of one value, with Save.
fn inline_field(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    key: InlineField,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let focused = host.focused_field(window) == Some(key);
    let reader = host.reader(root);
    let select = reader.focus_field.take_if(|field| *field == key).is_some();
    let Some(draft) = reader.field(key) else {
        return div().into_any_element();
    };
    let (words, unsaved, state) = (draft.words.clone(), draft.dirty(), draft.state.clone());
    let label = key.label(item);
    let refused = key.value(&words).err();
    let conflict = matches!(state, FieldState::Conflict(_));
    let part = |part| host.id((part, key as u64));
    let cancel = match (conflict, unsaved) {
        (true, _) => crate::design::RELOAD_DRAFT,
        (_, true) => "Discard",
        _ => "Cancel",
    };
    let cancel = kit::Button::quiet(part("world-field-cancel"), cancel).when(!conflict, |button| {
        button.name(format!("{cancel} {}", key.key()))
    });
    let close = on_note(cx, host, id, move |reader, _| reader.close_field(key));
    let cancel = cancel.reserve_label("Discard").on_click(close);
    let relation = (key == InlineField::Relationships).then(|| relation(host, id, key, cx));
    let enter = on_key(cx, move |root, _, index, _, _| {
        host.reader(root).save_field(key);
        host.settle(root, index);
    });
    let field = kit::TextField::new(
        host.id((key.input_id(), id.as_u128() as u64)),
        words.clone(),
    )
    .name(label)
    .placeholder(key.hint())
    .focus(select && unsaved)
    .focus_selected(select && !unsaved)
    .on_change(on_words(cx, move |root, words| {
        let reader = host.reader(root);
        if reader.showing() == Some(id) && reader.field(key).is_some() {
            reader.set_field_text(key, words);
        }
    }))
    .on_enter(enter)
    .on_escape(on_key(cx, move |root, _, _, window, cx| {
        let reader = host.reader(root);
        if !reader.field_unsaved(key) {
            reader.close_field(key);
        }
        window.focus(&root.focus, cx);
    }));
    let blocked = refused.clone();
    let blocked = blocked.or_else(|| (!unsaved).then(|| "No changes to save.".to_owned()));
    let save = if conflict {
        kit::Button::secondary(
            part("world-field-overwrite"),
            crate::design::OVERWRITE_DRAFT,
        )
    } else {
        let first = host == Host::World && focused && unsaved;
        let label = format!("Save {}", label.to_lowercase());
        kit::Button::primary_when(first, part("world-save-field"), label)
            .key_when("Ctrl+S", focused)
    };
    let save =
        save.blocked(blocked)
            .on_click(on_note(cx, host, id, move |reader, _| match conflict {
                true => reader.overwrite_field(key),
                false => reader.save_field(key),
            }));
    let error = refused.or(match state {
        FieldState::Failed(why) => Some(why),
        FieldState::Conflict(theirs) => {
            let now = match theirs.trim() {
                "" => "no value".to_owned(),
                theirs => format!("“{theirs}”"),
            };
            Some(format!(
                "The file now has {now} for {label}. Your words are safe until you choose."
            ))
        }
        _ => None,
    });
    let error = error.map(|error| kit::Message::new(kit::Tone::Error, error).small());
    let actions = kit::button::form_actions(cancel, save).pl(theme::L);
    let mut context = gpui::KeyContext::default();
    context.set(host.field_context(), key.key());
    let grow = div().flex_basis(px(120.0)).flex_grow(1.0).min_w_0();
    kit::wrapping_row()
        .max_w(theme::READER_MEASURE)
        .gap_y(theme::XS)
        .pl(theme::XS)
        .key_context(context)
        .child(value_label(label))
        .child(grow.child(field))
        .children(relation)
        .child(actions)
        .children(error.map(|error| div().w_full().child(error)))
        .into_any_element()
}

/// Adds the link of a chosen note after the role that the DM typed.
fn relation(
    host: Host,
    id: Uuid,
    key: InlineField,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let notes = ValueChoices {
        key: key.key(),
        leave_out: vec![id],
    };
    let picker = host.id(("world-relation", id.as_u128() as u64));
    kit::Picker::new(picker, "Link a note", notes, cx)
        .search_name("Find a related note")
        .placeholder("Link a note")
        .on_pick(move |root, pick, _, cx| {
            let Some((_, index)) = world(root) else {
                return kit::Answer::Took;
            };
            let kit::Pick::Row(to) = pick else {
                return kit::Answer::Took;
            };
            let reader = host.reader(root);
            let shown = reader.showing() == Some(id);
            let current = reader.field_words(key).filter(|_| shown);
            let (Some(at), Some(current)) = (index.position(to), current) else {
                return kit::Answer::Took;
            };
            let Some(words) = crate::world::add_relationship(current, &index.link_to(at)) else {
                return kit::Answer::Refused("Type a role before choosing a note.".into());
            };
            reader.set_field_text(key, &words);
            cx.notify();
            kit::Answer::Took
        })
}

fn join_form(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    form: Adding,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let id = item.entry.id;
    let number = id.as_u128() as u64;
    let read = theme::Density::Read;
    let edit = move |root: &mut SplatRoot, f: &dyn Fn(&mut Adding)| {
        let reader = host.reader(root);
        if reader.join_form(id).is_some()
            && let Some(form) = &mut reader.adding
        {
            f(form);
        }
    };
    let stat_block = form.stat_block.and_then(|id| index.position(id));
    let creatures = ValueChoices {
        key: "creature",
        leave_out: Vec::new(),
    };
    let picker = host.id(("world-join-stat", number));
    let mut picker = kit::Picker::new(picker, "Stat block", creatures, cx)
        .placeholder("Choose a stat block")
        .search_name("Find a stat block");
    if let Some(at) = stat_block {
        let chosen = &index.items[at];
        let words = format!("{} · {}", chosen.entry.name, chosen.owner);
        picker = picker.chosen(words, Some(chosen.entry.id));
    }
    let picker = picker.on_pick(move |root, pick, _, cx| {
        if let kit::Pick::Row(chosen) = pick {
            edit(root, &|form| form.stat_block = Some(chosen));
            cx.notify();
        }
        kit::Answer::Took
    });
    let save = host.reader(root).join_saves(item).then(|| {
        let label = "Save this as their stat block";
        kit::Checkbox::new(host.id("world-join-save"), label, form.save)
            .on_click(kit::clicked(cx, move |root| {
                edit(root, &|form| form.save = !form.save)
            }))
    });
    let sides = host.reader(root).sides.clone().unwrap_or_default();
    let side = (sides.len() > 1).then(|| {
        let options = kit::menu::side_options(sides);
        let side = host.id("world-join-side");
        let side = kit::Dropdown::keyed(side, "Side", options, Some(form.side.clone()));
        let side = side.on_select(kit::on_edit(cx, move |root, side: &String| {
            edit(root, &|form| side.clone_into(&mut form.side));
        }));
        kit::field("Side", None, None, side)
    });
    let error = form.total().err();
    let initiative = host.id(("world-join-initiative", number));
    let initiative = kit::TextField::new(initiative, form.initiative)
        .name("Initiative")
        .width(theme::L * 5.0)
        .on_change(on_words(cx, move |root, words| {
            edit(root, &|form| words.clone_into(&mut form.initiative));
        }))
        .on_enter(on_key(cx, move |root, _, index, _, _| {
            let reader = host.reader(root);
            if reader.showing() == Some(id) {
                reader.press_join();
                host.settle(root, index);
            }
        }));
    let help = SharedString::from("Leave empty to roll it.");
    let initiative = kit::field("Initiative", Some(help), error.map(Into::into), initiative);
    let missing = stat_block.is_none().then_some("Choose a stat block first.");
    let cancel = kit::Button::quiet(host.id("world-join-cancel"), "Cancel")
        .density(read)
        .on_click(on_note(cx, host, id, |reader, _| reader.adding = None));
    let add = kit::Button::secondary(host.id("world-join-add"), "Add to fight")
        .density(read)
        .blocked(missing.or(error))
        .on_click(on_note(cx, host, id, |reader, _| reader.press_join()));
    let title = format!("Add {} to the fight", item.entry.name);
    kit::v_flex()
        .gap(theme::S)
        .pt(theme::M)
        .max_w(theme::FORM_WIDTH)
        .child(kit::text(theme::Type::Strong, theme::colors().text, title))
        .child(kit::field("Stat block", None, None, picker))
        .children(save)
        .children(side)
        .child(initiative)
        .child(kit::button::form_actions(cancel, add))
}
