//! The values of a note: what they say, their fields and pickers, and the form that adds the
//! note to a fight.
use super::choices::ValueChoices;
use super::{Host, Item, SplatRoot, go, images, link_press, on_note, relationships};
use crate::gui::pages::world::{on_key, world};
use crate::gui::{icons, kit, theme};
use crate::lookup::{ContentIndex, card::Destination};
use crate::requests::Ask;
use crate::world::reader::{Adding, FieldState, PickAct, ValueShown};
use crate::world::{InlineField, WorldType, edit, is_link_list};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div,
    prelude::*, px,
};
use uuid::Uuid;

/// The choice that opens the relationships as the file has them.
pub(super) const AS_TEXT: &str = "Relationships as text";

const LABEL_COLUMN: Pixels = px(88.0);
pub(super) const FIELD_WIDTH: Pixels = px(208.0);

/// The values that say by themselves what they are.
const PLAIN: [&str; 6] = [
    "category",
    "occupation",
    "species",
    "pronouns",
    "status",
    "in",
];

fn change_id(host: Host, key: &str) -> gpui::ElementId {
    host.id(format!("world-change-{key}"))
}

fn picker_id(host: Host, key: &str) -> gpui::ElementId {
    host.id(format!("world-picker-{key}"))
}

/// Opens the choices of the place in the World reader, for a press outside the reader.
pub(in crate::gui::pages::world) fn open_places(window: &mut Window, cx: &mut gpui::App) {
    kit::picker::open(picker_id(Host::World, "in"), window, cx);
}

fn choices_id(host: Host, field: InlineField) -> gpui::ElementId {
    host.id(("world-usual", field as u64))
}

fn value_label(label: &'static str) -> gpui::Div {
    kit::secondary_text(match label {
        "Disposition toward party" => "Disposition",
        "Role in organization" => "Role",
        _ => label,
    })
}

/// One value of the line. It is as high as a field, so a field opens in its place.
fn fact(label: Option<gpui::Div>, value: impl IntoElement) -> gpui::Div {
    read_fact(label, value).min_h(theme::CONTROL_HEIGHT)
}

fn read_fact(label: Option<gpui::Div>, value: impl IntoElement) -> gpui::Div {
    kit::h_flex()
        .min_w_0()
        .max_w_full()
        .min_h(theme::MIN_TARGET)
        .children(label.map(|label| label.flex_none().pr(theme::XS)))
        .child(value)
}

/// The type and the values of a note in one line, where each value changes in its place. What
/// needs more room stands under the line. Lookup reads the values until `Edit fields`.
pub(super) fn values(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let id = item.entry.id;
    let picture = index.picture(item).is_some();
    let reader = host.reader(root);
    let form = reader.form;
    let rows = match item.entry.kind == "world" {
        true => reader.value_rows(item, index),
        false => Vec::new(),
    };
    if let Some(key) = reader.picker
        && !kit::menu::is_open(&picker_id(host, key), window, cx)
    {
        reader.escape();
    }
    let creation = reader.link_draft(id).map(|draft| {
        relationships::preview(host, id, draft.key, &draft.creation, index, window, cx)
    });
    let edits = host == Host::World || reader.edits_values();
    let writable = edits && edit::editable(item, index);
    let picking = reader.picker;
    let (mut line, mut unset) = (Vec::new(), Vec::new());
    let (mut fields, mut under) = (Vec::new(), Vec::new());
    if edits && edit::editable_text(item, index) {
        line.push(fact(None, super::type_menu(host, item, window, cx)));
    }
    for row in rows {
        let (key, label) = (row.key, row.label);
        let field = InlineField::of_key(key);
        // The keyboard comes back to the value, which has no button while its field is open.
        let stop = kit::focus::own_handle(&change_id(host, key), window, cx);
        let plain = matches!(row.value, ValueShown::Words(_) | ValueShown::Link(..));
        let plain = plain && PLAIN.contains(&key);
        if let Some(field) = field
            && let Some((words, waits)) = inline_field(root, host, item, index, field, window, cx)
        {
            match form {
                true => fields.push(fact(Some(value_label(label).w(LABEL_COLUMN)), words)),
                false => line.push(fact((!plain).then(|| value_label(label)), words)),
            }
            under.extend(waits);
            continue;
        }
        let press = change(host, id, key, cx);
        let menu = field.filter(|field| !field.choices(&item.entry).is_empty());
        let menu = menu.filter(|_| row.blocked.is_none());
        let opened = |field| kit::menu::is_open(&choices_id(host, field), window, cx);
        // A value from Add field has its place in the line while its choices are open.
        let open = picking == Some(key) || menu.is_some_and(opened);
        // A picture that shows needs no words.
        let shows = key == "image" && picture;
        if !writable && (shows || row.value == ValueShown::NotSet) {
            continue;
        }
        if writable && (row.value == ValueShown::NotSet || shows) && !open {
            let words = match key {
                "image" => {
                    unset.extend(images::items(host, id, label, row.blocked.as_deref(), cx));
                    format!("{label} path")
                }
                "relationships" => {
                    let relate = on_note(cx, host, id, |reader, _| reader.press_relate());
                    unset.push(kit::MenuItem::new("Relationship…").on_click(relate));
                    AS_TEXT.to_owned()
                }
                _ => label.to_owned(),
            };
            let item = kit::MenuItem::new(words).blocked(row.blocked);
            unset.push(match menu {
                Some(field) => item.on_click(move |_, window, cx| {
                    kit::menu::open_popup(choices_id(host, field), window, cx);
                }),
                None => item.on_click(press),
            });
            continue;
        }
        if let ValueShown::PlaceChoices(_) = row.value {
            under.push(place_chooser(host, id, index, cx).into_any_element());
        }
        // A named relationship already introduces its link ("Watches Twin").
        // Keep the field label for bare links and when editing the raw text.
        let named = matches!(&row.value, ValueShown::Relationships(all)
            if all.iter().all(|one| !one.word.is_empty() && !one.name.is_empty()));
        let label = (!plain && !named).then(|| value_label(label));
        let name = format!("Change {}", row.label);
        if !writable {
            let ids = |part| host.id(part);
            let open = &mut link_press(host, cx);
            let form = if edits { Form::Value } else { Form::Read };
            let shown = shown(&ids, form, item, key, row.value, index, open);
            line.push(read_fact(label, div().min_w_0().pr(theme::XS).child(shown)));
            continue;
        }
        let value = if let Some(field) = menu {
            let words = match row.value {
                ValueShown::Words(words) => words,
                _ => "not set".to_owned(),
            };
            let button = kit::Button::value(change_id(host, key), words).name(name);
            let button = button.track(&stop).hint(row.label);
            choices(host, item, field, button, cx).into_any_element()
        } else if let ValueShown::Relationships(all) = row.value {
            let button = kit::IconButton::link_caret(change_id(host, key), name);
            relationships::shown(host, id, all, index, (button.track(&stop), press), cx)
        } else if let ValueShown::Words(words) = &row.value
            && field.is_some()
            && key != "image"
        {
            let button = kit::Button::value(change_id(host, key), words.clone()).name(name);
            let button = button.track(&stop).hint(row.label);
            button.on_click(press).into_any_element()
        } else {
            let control = change_id(host, key);
            let button = match row.value {
                ValueShown::Link(..) | ValueShown::Groups(_) | ValueShown::Missing(_) => {
                    kit::IconButton::link_caret(control, name)
                }
                _ => kit::IconButton::new(control, icons::DOWN, name),
            };
            let button = button.track(&stop);
            let now = match row.value {
                ValueShown::Link(at, _) => Some(at),
                _ => None,
            };
            // The one link of a value that leads to nothing opens the choices of the value.
            let one = row.blocked.is_none() && matches!(row.value, ValueShown::Missing(_));
            let form = match one {
                true => Form::Repair(find_lost(host, id, key, cx)),
                false => Form::Value,
            };
            let ids = |part| host.id(part);
            let open = &mut link_press(host, cx);
            let shown = shown(&ids, form, item, key, row.value, index, open);
            if picking == Some(key) {
                let finding = host.reader(root).finding_lost == Some(key);
                let now = (now, finding);
                picker_of(host, item, index, key, now, (shown, button), (window, cx))
            } else {
                let list = !crate::world::link_values(&item.entry, key).is_empty();
                let button = match list {
                    true => {
                        group_menu(host, item, index, key, button, window, cx).into_any_element()
                    }
                    false => button
                        .blocked(row.blocked)
                        .on_click(press)
                        .into_any_element(),
                };
                let value = kit::h_flex().min_w_0().child(shown);
                value.child(button).into_any_element()
            }
        };
        line.push(fact(label, value));
    }
    let find = host.jump(root).find.clone();
    let add = writable.then(|| {
        let edit = on_note(cx, host, id, |reader, _| reader.edit_text_fields());
        let button = kit::Button::quiet(host.id("world-add-field"), "Add field");
        let button = button.icon_after(icons::DOWN).small().compact().flush();
        let stop = kit::focus::own_handle(&host.id("world-add-field"), window, cx);
        let button = button.track(&stop);
        let mut menu = kit::MenuButton::new(host.id("world-fields"), button)
            .item(kit::MenuItem::new("Edit text fields").on_click(edit));
        for (at, item) in unset.into_iter().enumerate() {
            menu = menu.item(if at == 0 { item.rule_before() } else { item });
        }
        fact(None, menu).into_any_element()
    });
    let done = (writable && host == Host::Lookup && !form).then(|| {
        let done = kit::Button::quiet(host.id("world-values-done"), "Done");
        let close = on_note(cx, host, id, |reader, _| reader.done());
        fact(None, done.compact().flush().on_click(close)).into_any_element()
    });
    let facts = line.into_iter();
    let mut facts = facts.map(|fact| kit::find::searched(Some(&find), kit::find::line(fact)));
    // Move the last fact with its controls. They can still wrap within a narrow pane.
    let tail = add.map(|add| {
        let last = facts.next_back().into_iter();
        kit::fact::dotted_line(last.chain([add]).chain(done))
            .flex_shrink(1.)
            .min_w_0()
            .into_any_element()
    });
    let mut column = kit::v_flex()
        .max_w(theme::LIST_MEASURE)
        .child(kit::fact::dotted_line(facts.chain(tail)));
    if !fields.is_empty() {
        let done = kit::Button::secondary(host.id("world-fields-done"), "Done")
            .density(theme::Density::Read)
            .on_click(on_note(cx, host, id, |reader, _| reader.done()));
        let form = kit::wrapping_row().gap_x(theme::L).gap_y(theme::XS);
        let fields = form.children(fields);
        let done = kit::h_flex().py(theme::S).child(done);
        column = column.child(fields).child(done);
    }
    // The buttons of a message reach over its line.
    let under = under.into_iter().map(|part| div().pt(theme::S).child(part));
    column = column.children(under);
    column = column.children(creation);
    column.children(relationships::form(root, host, id, index, window, cx))
}

/// The type of a note and the values that say who or what it is, for a reader that changes none.
pub(crate) fn plain(
    name: &str,
    item: &Item,
    index: &ContentIndex,
    reader: &crate::world::Reader,
    mut open: impl FnMut(Destination) -> OpenNote,
) -> gpui::Div {
    let ids = |part: gpui::ElementId| {
        gpui::ElementId::NamedChild(std::sync::Arc::new(part), name.to_owned().into())
    };
    let kind = kit::secondary_text(super::type_words(item)).pr(theme::XS);
    let mut line = vec![read_fact(None, kind)];
    if item.entry.kind == "world" {
        let rows = reader.value_rows_of(item, index, |key| PLAIN.contains(&key));
        for row in rows {
            if row.value == ValueShown::NotSet {
                continue;
            }
            let shown = shown(&ids, Form::Read, item, row.key, row.value, index, &mut open);
            line.push(read_fact(None, div().min_w_0().pr(theme::XS).child(shown)));
        }
    }
    kit::fact::dotted_line(line)
}

/// Opens the field or the choices of a value. The choices open in the press itself, so that the
/// keyboard comes back to the control of the press.
fn change(
    host: Host,
    id: Uuid,
    key: &'static str,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let press = on_note(cx, host, id, move |reader, _| reader.press_change(key));
    move |event, window, cx| {
        press(event, window, cx);
        if InlineField::of_key(key).is_none() {
            kit::picker::open(picker_id(host, key), window, cx);
        }
    }
}

/// Where the note is in the fight that runs, or the form that adds it.
pub(super) fn fight(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if !crate::world::fights(&item.entry) {
        return None;
    }
    let id = item.entry.id;
    let reader = host.reader(root);
    if let Some((arrival, initiative)) = reader.in_run.get(&id).copied() {
        let initiative = initiative.map_or("unknown".to_owned(), |n| n.to_string());
        let words = format!("In the run · initiative {initiative}");
        let status = kit::Status::new(icons::RUN, words, theme::colors().accent);
        let link = kit::status_link(host.id("world-in-run"), status);
        let show = kit::clicked(cx, move |root| {
            host.reader(root).asks.push(Ask::Arrival(arrival));
        });
        return Some(link.on_click(show).into_any_element());
    }
    let form = reader.join_form(id).cloned()?;
    reader.adding.as_mut()?.open_search = false;
    Some(join_form(root, host, item, index, form, window, cx).into_any_element())
}

/// The usual words of a value in a menu, with the field for others, and Clear while it has one.
fn choices(
    host: Host,
    item: &Item,
    field: InlineField,
    button: kit::Button,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let id = item.entry.id;
    let button = button.icon_after(icons::DOWN);
    let mut menu = kit::MenuButton::new(choices_id(host, field), button);
    for &word in field.choices(&item.entry) {
        let choose = on_note(cx, host, id, move |reader, _| match field {
            InlineField::Visibility => reader.choose_words(field, word),
            _ => reader.choose_words(field, &word.to_lowercase()),
        });
        let choice = kit::MenuItem::new(crate::design::reader::human_label(word));
        let now = field.says(&item.entry, word);
        menu = menu.item(choice.checked(now).on_click(choose));
    }
    if field != InlineField::Visibility {
        let other = change(host, id, field.key(), cx);
        menu = menu.item(kit::MenuItem::new("Other…").on_click(other));
    }
    if field.says(&item.entry, "") {
        return menu;
    }
    let clear = on_note(cx, host, id, move |reader, _| {
        reader.choose_words(field, "")
    });
    menu.item(kit::MenuItem::new("Clear value").removal().on_click(clear))
}

/// The links of a list: one more, or one less.
fn group_menu(
    host: Host,
    item: &Item,
    index: &ContentIndex,
    key: &'static str,
    button: kit::Button,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let (id, menu) = (item.entry.id, host.id(format!("world-links-{key}")));
    let open = kit::menu::is_open(&menu, window, cx);
    let add = change(host, id, key, cx);
    let menu = kit::MenuButton::new(menu, button);
    let mut menu = menu.item(kit::MenuItem::new("Add another…").on_click(add));
    let links = || crate::world::linked_value(item, index, key);
    let Some(ValueShown::Groups(names)) = open.then(links) else {
        return menu;
    };
    // A row is its link, not its place: the list can change while the menu is open.
    let links = crate::world::link_values(&item.entry, key).iter().cloned();
    for (link, (name, _)) in links.zip(names) {
        let row = kit::MenuItem::keyed(format!("remove-{link:?}"), format!("Remove {name}"));
        let row = row.removal();
        let remove = on_note(cx, host, id, move |reader, _| {
            reader.remove_link(key, &link)
        });
        menu = menu.item(row.on_click(remove));
    }
    menu
}

type OpenNote = crate::gui::pages::world::Handler<gpui::ClickEvent>;

/// Opens the choices of a value whose link leads to nothing, with a search for its name.
fn find_lost(host: Host, id: Uuid, key: &'static str, cx: &mut Context<SplatRoot>) -> OpenNote {
    let press = on_note(cx, host, id, move |reader, _| reader.press_lost(key));
    Box::new(move |event, window, cx| {
        press(event, window, cx);
        kit::picker::open(picker_id(host, key), window, cx);
    })
}

enum Form {
    /// A line that is only read.
    Read,
    Value,
    /// A value whose one link leads to nothing, and the press that finds it.
    Repair(OpenNote),
}

pub(super) const NOT_FOUND: &str = " · Not found";
pub(super) const SEVERAL: &str = " · Several notes have this name";

/// A wrapping link leaves XS before its caret. Keep that inset when words end the value.
pub(super) fn link_suffix(words: gpui::Div, end: &str) -> gpui::Div {
    words
        .min_w_0()
        .when(end.is_empty(), |words| words.pr(theme::XS))
}

/// A link warning has the same size and spacing as a status, including in a relationship.
pub(super) fn link_warning(why: &str, end: &str) -> gpui::Div {
    let warning = kit::text(
        theme::Type::Small,
        theme::colors().result.warning,
        format!("{why}{end}"),
    );
    link_suffix(warning, end)
}

/// The status qualifies the linked note. The comma separates it from the next note.
pub(super) fn named_link(link: kit::Link, item: &Item, end: &'static str) -> AnyElement {
    let status = crate::world::status_beside_name(&item.entry);
    if status.is_empty() {
        return link.ends_with(end, theme::colors().text).into_any_element();
    }
    kit::wrapping_row()
        .min_w_0()
        .items_baseline()
        .child(link)
        .child(link_suffix(
            kit::secondary_text(format!("({status}){end}")),
            end,
        ))
        .into_any_element()
}

/// Why a link of a value leads to no note, and the choice when several notes have its name.
pub(crate) fn lost(
    held: Option<&serde_yaml_ng::Value>,
    index: &ContentIndex,
) -> (&'static str, Option<Destination>) {
    let several = held.and_then(|held| index.name_choice(held));
    (several.as_ref().map_or(NOT_FOUND, |_| SEVERAL), several)
}

/// The key of a link in a line is its target and its number among equal ones, so it keeps the
/// keyboard when the file changes the order.
pub(super) fn link_key(
    seen: &mut std::collections::HashMap<String, u64>,
    name: String,
) -> gpui::ElementId {
    let count = seen.entry(name.clone()).or_default();
    *count += 1;
    gpui::ElementId::NamedInteger(name.into(), *count - 1)
}

/// A value that is no button: a link, or what is wrong with it.
fn shown(
    ids: &dyn Fn(gpui::ElementId) -> gpui::ElementId,
    form: Form,
    item: &Item,
    key: &'static str,
    value: ValueShown,
    index: &ContentIndex,
    open: &mut dyn FnMut(Destination) -> OpenNote,
) -> AnyElement {
    use theme::Type::{Body, Small};
    let c = theme::colors();
    let (quiet, mut repair) = match form {
        Form::Read => (true, None),
        Form::Value => (false, None),
        Form::Repair(press) => (false, Some(press)),
    };
    let (ty, color) = match quiet {
        true => (Small, c.muted),
        false => (Body, c.text),
    };
    let words = |ty, color, text: String| kit::text(ty, color, text).min_w_0();
    let mut seen = Default::default();
    let mut link_id = |to: String| ids(link_key(&mut seen, format!("{key}-{to}")));
    let mut link = |name: String,
                    target: Option<usize>,
                    held: Option<&serde_yaml_ng::Value>,
                    end: &'static str| {
        let Some(at) = target else {
            let (why, several) = lost(held, index);
            let name = match (repair.take(), several) {
                (Some(press), _) => {
                    let label = format!("Choose or make {name}");
                    let link = kit::Link::new(link_id(String::new()), name)
                        .wrap()
                        .name(label);
                    let mark = kit::icon(icons::WARN, ty, c.result.warning).mr(theme::XS);
                    kit::h_flex().child(mark).child(link.on_click(press))
                }
                (None, Some(to)) => {
                    let link = Some(to.clone());
                    let link = kit::Link::object(link_id(name.clone()), name, link).wrap();
                    kit::h_flex().child(link.on_click(open(to)))
                }
                (None, None) => words(ty, c.result.warning, format!("{} {name}", icons::WARN)),
            };
            let lost = link_warning(why, end);
            let row = kit::wrapping_row().min_w_0().items_baseline();
            return row.child(name).child(lost).into_any_element();
        };
        let id = link_id(index.items[at].entry.id.to_string());
        let to = index.object_at(at, None);
        let link = kit::Link::object(id, name, Some(to.clone()))
            .wrap()
            .when(quiet, kit::Link::small)
            .on_click(open(to));
        named_link(link, &index.items[at], end)
    };
    let value = match value {
        ValueShown::Link(at, name) => link(name, Some(at), None, ""),
        ValueShown::Missing(name) => {
            link(name, None, crate::world::reader_field(&item.entry, key), "")
        }
        ValueShown::Groups(groups) => {
            let held = crate::world::link_values(&item.entry, key);
            let links = groups.into_iter().zip(held);
            let last = links.len().saturating_sub(1);
            let links = links.enumerate().map(|(at, ((name, target), held))| {
                let end = if at == last { "" } else { "," };
                link(name, target, Some(held), end)
            });
            let row = kit::wrapping_row().min_w_0().gap_x(theme::S);
            row.children(links.collect::<Vec<_>>()).into_any_element()
        }
        ValueShown::PlaceChoices(text) => {
            words(ty, c.result.warning, format!("{} {text}", icons::WARN)).into_any_element()
        }
        ValueShown::NotSet => words(Small, c.muted, "not set".into()).into_any_element(),
        ValueShown::NotRead => words(Small, c.result.warning, "not read".into()).into_any_element(),
        ValueShown::Relationships(all) => {
            relationships::links(ids, all, index, open).into_any_element()
        }
        ValueShown::Words(text) if key == "image" => {
            let target = crate::world::image_target(&item.entry).unwrap_or(&text);
            let lost = crate::world::image_words(&index.image(target), target, str::to_owned);
            words(Small, c.result.warning, lost).into_any_element()
        }
        ValueShown::Words(text) => words(ty, color, text).into_any_element(),
    };
    div().min_w_0().child(value).into_any_element()
}

pub(super) const FACE: Pixels = px(72.0);
const BANNER: Pixels = px(160.0);

/// The picture of the note, as its row has it: at the end of its title, or over the title of a place.
pub(super) fn picture(
    host: Host,
    item: &Item,
    index: &ContentIndex,
) -> (Option<AnyElement>, Option<AnyElement>) {
    use kit::markdown::PictureForm;
    let kind = crate::world::world_type(&item.entry);
    let person = kind == WorldType::NPC || kind.as_str() == "creature";
    let place = kind == WorldType::LOCATION;
    let Some((name, path)) = index.picture(item) else {
        return (None, None);
    };
    let id = host.id(format!("world-image-{}", item.entry.id));
    let form = match (person, place) {
        (true, _) => PictureForm::Portrait(FACE),
        (_, true) => PictureForm::Banner(BANNER),
        _ => PictureForm::Whole(theme::XXL * 3.0),
    };
    let picture = kit::markdown::image_preview(id, path.to_owned(), name.to_owned(), form);
    let picture = Some(div().flex_none().child(picture).into_any_element());
    if place {
        (None, picture)
    } else {
        (picture, None)
    }
}

/// The notes that a place's name can mean, with a button that writes the whole path.
fn place_chooser(
    host: Host,
    id: Uuid,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let words = format!("{} Choose one.", crate::lookup::card::LINK_MANY);
    let column = kit::v_flex()
        .gap(theme::XS)
        .child(kit::secondary_text(words));
    let choices = index.place_choices(id).into_iter().map(|at| {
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
        kit::wrapping_row()
            .gap_x(theme::L)
            .child(link)
            .child(choose)
    });
    column.children(choices.collect::<Vec<_>>())
}

/// Keep the short list below the field when it fits in a compact window.
/// In taller windows let the list use the free height on the larger side.
fn stat_blocks(
    picker: kit::Picker<SplatRoot, ValueChoices>,
    window: &Window,
) -> kit::Picker<SplatRoot, ValueChoices> {
    let picker = picker.search_name("Find a stat block");
    if window.viewport_size().height > px(crate::gui::WINDOW_SIZE.1) {
        picker.wide_rows(theme::PANEL_MIN_WIDTH)
    } else {
        picker
    }
}

/// The value with the search for another one, which lies under it.
fn picker_of(
    host: Host,
    item: &Item,
    index: &ContentIndex,
    key: &'static str,
    (now, finding): (Option<usize>, bool),
    (shown, button): (AnyElement, kit::Button),
    (window, cx): (&Window, &mut Context<SplatRoot>),
) -> AnyElement {
    let id = item.entry.id;
    let value = crate::world::linked_value(item, index, key);
    let set = value != ValueShown::NotSet;
    let (links, lost) = match value {
        ValueShown::Groups(links) => (links, String::new()),
        ValueShown::Missing(name) if finding => (Vec::new(), name),
        _ => Default::default(),
    };
    let linked = links.iter().filter_map(|(_, at)| *at);
    let linked = linked.map(|at| index.items[at].entry.id);
    let leave_out: Vec<_> = std::iter::once(id).chain(linked).collect();
    let label = crate::world::field_label(key, item);
    let search = match key {
        "in" | "connected_locations" | "territory" | "relevant_locations" => "Find a location",
        "home" => "Find a home base",
        "part_of" => "Find an organization",
        _ => "Find a note",
    };
    let choices = ValueChoices::new(key, leave_out).creating(host);
    let mut part = kit::Picker::new(picker_id(host, key), label, choices, cx)
        .on_value(shown, button)
        .initial_search(lost);
    part = match key {
        "creature" => stat_blocks(part, window),
        _ => part.search_name(search),
    };
    if let Some(at) = now {
        let item = &index.items[at];
        part = part.chosen(item.name_with_file(), Some(item.entry.id));
    }
    part = part.removal((set && !is_link_list(key)).then_some("Clear value"));
    if let Some(definition) = crate::world::field_creation(key) {
        let by_type = move |root: &mut SplatRoot,
                            words: &str,
                            window: &mut Window,
                            cx: &mut Context<SplatRoot>| {
            if let Some(new) = relationships::creation(root, host, id, key, words)
                && host.reader(root).start_link(id, key, new)
            {
                kit::menu::open_popup(relationships::type_menu(host), window, cx);
            }
        };
        let command = part
            .choices_width(theme::FORM_WIDTH)
            .create(definition.command);
        part = command.create_alternate("Create by type…", by_type);
    }
    part.on_pick(move |root, pick, window, cx| {
        let Some((_, index)) = world(root) else {
            return kit::Answer::Took;
        };
        let act = match pick {
            kit::Pick::Row(to) => match index.position(to) {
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
        if reader.picker != Some(key) || reader.showing() != Some(id) {
            return kit::Answer::Took;
        }
        if reader.pick(act) {
            kit::picker::open(picker_id(host, key), window, cx);
            return kit::Answer::Deferred;
        }
        if reader.picker.is_some()
            && let Some(error) = reader.acts.take_refusal()
        {
            return kit::Answer::Refused(error.into());
        }
        host.settle(root, &index);
        cx.notify();
        kit::Answer::Took
    })
    .into_any_element()
}

/// The open words of one value, and what is wrong with them.
fn inline_field(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    key: InlineField,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<(gpui::Div, Option<AnyElement>)> {
    let id = item.entry.id;
    let focused = host.focused_field(window) == Some(key);
    let reader = host.reader(root);
    let draft = reader.field(key)?;
    let (words, unsaved, state) = (draft.words.clone(), draft.dirty(), draft.state.clone());
    // Keep the original room until the draft outgrows it. Expand once to the form
    // width so the arrow does not move with each new letter.
    let original = draft.opened_with();
    let width = if reader.form
        || matches!(state, FieldState::Conflict(_))
        || original.is_empty()
        || matches!(
            key,
            InlineField::Tags | InlineField::Aliases | InlineField::Relationships
        ) {
        FIELD_WIDTH
    } else {
        let needed = |text| {
            kit::measure::width(window, theme::Type::Body, text) + kit::IconButton::SIZE + theme::S
        };
        let opening = needed(original).clamp(theme::XXL * 3., FIELD_WIDTH);
        if words != original && opening < FIELD_WIDTH && needed(&words) > opening {
            FIELD_WIDTH
        } else {
            opening
        }
    };
    let suggestions = super::suggestions::Target::Field(draft).id(host, id);
    let select = reader.focus_field.take_if(|field| *field == key).is_some();
    let links = key == InlineField::Relationships;
    if select
        || focused
        || links && kit::menu::is_open(&relation_id(host, id), window, cx)
        || kit::menu::is_open(&suggestions, window, cx)
    {
        reader.types_in(key);
    }
    let label = key.label(item);
    let finish = on_key(cx, move |root, _, index, _, _| {
        host.reader(root).finish_field(key);
        host.settle(root, index);
    });
    let change = |replayed| {
        kit::on_edit(cx, move |root, words: &str| {
            let reader = host.reader(root);
            if reader.showing() == Some(id) && reader.field(key).is_some() {
                reader.change_field_text(key, words, replayed);
            }
        })
    };
    let field = kit::TextField::new(
        host.id((key.input_id(), id.as_u128() as u64)),
        words.clone(),
    )
    .name(label)
    .placeholder(key.hint())
    .tight()
    .focus(select && unsaved)
    .focus_selected(select && !unsaved)
    .on_change(change(false))
    .on_replay(change(true))
    .on_enter(finish);
    let field = if key.choices(&item.entry).is_empty() {
        let suggestions = super::suggestions::Target::Field(reader.field(key)?);
        suggestions.render((host, id), index, label, field, window, cx)
    } else {
        field.into_any_element()
    };
    let mut context = gpui::KeyContext::default();
    context.set(host.field_context(), key.key());
    let field = kit::wrapping_row()
        .gap(theme::XS)
        .pr(theme::XS)
        .key_context(context.clone())
        .child(div().w(width).child(field))
        .children(links.then(|| relation(host, id, key, cx)));

    let conflict = matches!(state, FieldState::Conflict(_));
    let refused = key.value(&words).err();
    let mut tone = kit::Tone::Error;
    let wrong = match state {
        FieldState::Failed(why) => why,
        FieldState::Conflict(theirs) => {
            let now = match theirs.trim() {
                "" => "no value".to_owned(),
                theirs => format!("“{theirs}”"),
            };
            format!("The file now has {now} for {label}. Your words are safe until you choose.")
        }
        FieldState::Idle if unsaved => {
            tone = kit::Tone::Warning;
            let unsaved = || format!("Your words for {label} are not saved.");
            refused.clone().unwrap_or_else(unsaved)
        }
        _ => return Some((field, None)),
    };
    let message = kit::Message::new(tone, wrong).small();
    let part = |part| host.id((part, key as u64));
    let small = label.to_lowercase();
    let (discard, save) = match conflict {
        true => (crate::design::RELOAD_DRAFT, crate::design::OVERWRITE_DRAFT),
        false => ("Discard", "Save"),
    };
    let named = |button: kit::Button, words: &str| match conflict {
        true => button,
        false => button.name(format!("{words} {small}")),
    };
    let discard = kit::Button::secondary(part("world-field-discard"), discard);
    let save_words = kit::Button::secondary(part("world-field-save"), save);
    let discard = named(discard, "Discard").density(theme::Density::Read);
    let save = named(save_words, "Save").density(theme::Density::Read);
    let close = on_note(cx, host, id, move |reader, _| reader.close_field(key));
    let write = on_note(cx, host, id, move |reader, _| match conflict {
        true => reader.overwrite_field(key),
        false => reader.save_field(key),
    });
    let message = message.action(discard.on_click(close));
    let message = message.action(save.blocked(refused).on_click(write));
    let message = div().key_context(context).child(message);
    Some((field, Some(message.into_any_element())))
}

fn relation_id(host: Host, note: Uuid) -> gpui::ElementId {
    host.id(("world-relation", note.as_u128() as u64))
}

/// Adds the link of a chosen note after the role that the DM typed.
fn relation(
    host: Host,
    id: Uuid,
    key: InlineField,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let notes = ValueChoices::new(key.key(), [id]);
    kit::Picker::new(relation_id(host, id), "Link a note", notes, cx)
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
            reader.focus_field = Some(key);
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
    window: &Window,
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
    let creatures = ValueChoices::new("creature", []);
    let picker = host.id(("world-join-stat", number));
    let picker = kit::Picker::new(picker, "Stat block", creatures, cx)
        .open_search(form.open_search)
        .placeholder("Choose a stat block")
        .search_heading(format!("Stat block for {}", item.entry.name));
    let mut picker = stat_blocks(picker, window);
    if let Some(at) = stat_block {
        let chosen = &index.items[at];
        let source = chosen.file_clue.as_deref().unwrap_or(&chosen.owner);
        let words = format!("{} · {source}", chosen.entry.name);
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
        .on_change(kit::on_edit(cx, move |root, words: &str| {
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
    let waits = match (stat_block, form.stat_block) {
        (Some(_), Some(id)) => index.one_file(id).err(),
        _ => Some("Choose a stat block first.".to_owned()),
    };
    let close = |reader: &mut crate::world::reader::Reader, _: &ContentIndex| reader.adding = None;
    let leave = on_note::<()>(cx, host, id, close);
    let cancel = kit::Button::quiet(host.id("world-join-cancel"), "Cancel")
        .density(read)
        .on_click(on_note(cx, host, id, close));
    let add = kit::Button::secondary(host.id("world-join-add"), "Add to fight")
        .density(read)
        .blocked(waits.or_else(|| error.map(str::to_owned)))
        .on_click(on_note(cx, host, id, |reader, _| reader.press_join()));
    let title = format!("Add {} to the fight", item.entry.name);
    kit::pane_step::form(Default::default(), move |window, cx| leave(&(), window, cx))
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
