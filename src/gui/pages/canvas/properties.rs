//! The type and the place fields of a card's note. World's reader makes each change.
use super::Subject;
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::world::{self, reader};
use crate::gui::theme::{Density, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::lookup::{ContentIndex, Item};
use crate::persistence::Campaign;
use crate::world::model::{FINISH_FIELD_EDIT, NOT_FOUND_WORDS, PickAct, ValueShown, missing_text};
use crate::world::{Nav, Reader, edit};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    div, px,
};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct State {
    reader: Option<Box<Reader>>,
    writes: splat_campaign::changes::FileWrites,
}

fn active_reader<'a>(
    root: &'a mut SplatRoot,
    campaign: &Campaign,
    item: &Item,
    index: &ContentIndex,
) -> &'a mut Reader {
    let state = &mut root.pages.canvas.active.properties;
    let new = || Box::new(root.app.world_notes.reader());
    let reader = state.reader.get_or_insert_with(new);
    if state.writes.changed() {
        reader.end_superseded();
    }
    reader.open_item(item);
    reader.check_disk(index, Some(campaign));
    reader
}

fn editing(root: &SplatRoot, id: Uuid, campaign: &Campaign) -> bool {
    root.app.world_page.reader.reviewing(id, campaign)
}

/// Do `apply` if the card still shows the note that the DM saw.
fn act(
    root: &mut SplatRoot,
    owner: &Subject,
    apply: impl FnOnce(&mut Reader, &Item, &ContentIndex, &Campaign) -> Option<Nav>,
) -> kit::Answer {
    let (Some((campaign, index)), Some(at)) =
        (world::world(root), super::resolved(root, &owner.card))
    else {
        return kit::Answer::Took;
    };
    let item = &index.items[at];
    if Subject::new(root, &owner.card, &campaign, item) != *owner || !edit::editable(item, &index) {
        return kit::Answer::Took;
    }
    if editing(root, item.entry.id, &campaign) {
        return kit::Answer::Refused(FINISH_FIELD_EDIT.as_str().to_owned().into());
    }
    if super::selected(root) != Some(owner.card.as_str()) {
        super::choose_card(root, &owner.card);
    }
    let world = &root.app.world_page.reader;
    let (played, day) = (world.played.clone(), world.day);
    let reader = active_reader(root, &campaign, item, &index);
    (reader.played, reader.day) = (played, day);
    if let Some(Nav::Reload(id)) = apply(reader, item, &index, &campaign) {
        root.app.world_page.reload.add(index.changed_note(id));
    }
    kit::Answer::Took
}

pub(super) fn result(
    root: &mut SplatRoot,
    card: &str,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let (Some((campaign, index)), Some(at)) = (world::world(root), super::resolved(root, card))
    else {
        return Vec::new();
    };
    let item = &index.items[at];
    if !edit::editable(item, &index) {
        return Vec::new();
    }
    let owner = Subject::new(root, card, &campaign, item);
    let blocked = editing(root, item.entry.id, &campaign);
    let reader = active_reader(root, &campaign, item, &index);
    let lines = reader.place_feedback(item, &campaign, blocked);
    let press = kit::messages::handler(cx, move |root, press, _, cx| {
        if super::selected(root) == Some(owner.card.as_str()) {
            act(root, &owner, |reader, item, _, campaign| {
                let id = Some(item.entry.id);
                reader.footer_press(press, id, campaign, None).0
            });
            cx.notify();
        }
    });
    kit::messages::lines("canvas-place-result", scope, lines, press)
}

/// The words of a value, and the place that its picker marks.
fn shown_value(value: ValueShown, index: &ContentIndex) -> (String, Option<Uuid>) {
    let words = match value {
        ValueShown::Link(at, name) => return (name, Some(index.items[at].entry.id)),
        ValueShown::Groups(groups) => {
            let names = groups.into_iter().map(|(name, target)| match target {
                Some(_) => name,
                None => missing_text(&name),
            });
            names.collect::<Vec<_>>().join(", ")
        }
        ValueShown::NotSet => "Not set".to_owned(),
        ValueShown::NotRead => "Not read".to_owned(),
        ValueShown::Missing(name) => format!("{}{NOT_FOUND_WORDS}", missing_text(&name)),
        ValueShown::Words(words) | ValueShown::PlaceChoices(words) => words,
    };
    (words, None)
}

fn place_picker(
    owner: Subject,
    words: String,
    chosen: Option<Uuid>,
    blocked: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = owner.file.id();
    let name = format!(
        "canvas-place-{}-{}-{}-{id}",
        owner.campaign, owner.board, owner.card
    );
    let choices = reader::place_choices(id);
    kit::Picker::new(ElementId::Name(name.into()), "Change Place", choices, cx)
        .one_line()
        .density(Density::Read)
        .chosen(words, chosen)
        .search_name("Find a location")
        .clear("Clear value")
        .blocked(blocked.then(|| FINISH_FIELD_EDIT.as_str().to_owned()))
        .on_pick(move |root, pick, _, cx| {
            if let kit::Pick::Row(to) = &pick
                && let Some(index) = root.app.lookup.index()
                && let Some(at) = index.position(*to)
                && index.items[at].entry.kind != "world"
            {
                return kit::Answer::Refused(reader::NEEDS_TYPE.into());
            }
            cx.notify();
            act(root, &owner, |reader, item, index, campaign| {
                let pick = match pick {
                    kit::Pick::Row(to) => PickAct::Match(index.position(to)?),
                    kit::Pick::Clear => PickAct::Clear,
                    kit::Pick::Create(_) => return None,
                };
                reader.press_change("in", item);
                reader.pick_and_change(pick, item, index, campaign)
            })
        })
        .into_any_element()
}

/// The fields above the words of a card, and their height. The height of a card's fields is the
/// same with and without the picker, so the words stay still when the card is selected.
pub(super) fn render(
    root: &mut SplatRoot,
    card: &str,
    kind: Option<String>,
    active: bool,
    cx: &mut Context<SplatRoot>,
) -> (Option<AnyElement>, Pixels) {
    let line = Density::Read.control();
    let mut height = if kind.is_some() { line } else { px(0.) };
    let mut type_row = kind.map(|kind| {
        let kind = kit::secondary_text(kind).min_w_0().truncate();
        kit::h_flex()
            .min_w_0()
            .gap(XS)
            .h(line)
            .flex_none()
            .child(kind)
    });
    let mut fields = kit::v_flex().flex_none().min_w_0();
    let (Some((campaign, index)), Some(at)) = (world::world(root), super::resolved(root, card))
    else {
        return (None, px(0.));
    };
    let item = &index.items[at];
    let rows = match edit::editable(item, &index) {
        true => root.app.world_page.reader.value_rows(item, &index),
        false => Vec::new(),
    };
    for row in rows {
        let place = row.key == "in";
        let unset = matches!(row.value, ValueShown::NotSet);
        if !matches!(row.key, "in" | "home" | "part_of") || unset && !place {
            continue;
        }
        let change = place && !super::connect_mode(root) && (active || !unset);
        let (mut words, chosen) = shown_value(row.value, &index);
        let value = if change {
            if unset {
                words = "Choose a place".to_owned();
            }
            let owner = Subject::new(root, card, &campaign, item);
            let blocked = editing(root, item.entry.id, &campaign);
            place_picker(owner, words, chosen, blocked, cx)
        } else {
            kit::text::one_line(Type::Small, colors().text, words.clone())
                .id(ElementId::Name(format!("canvas-{card}-{}", row.key).into()))
                .with_tooltip(words)
                .into_any_element()
        };
        let value = div().min_w_0().flex_1().child(value);
        if unset && let Some(kind) = type_row.take() {
            type_row = Some(kind.child(value));
            continue;
        }
        let row_height = if place { line } else { Type::Small.line_px() };
        height += row_height;
        let label = kit::secondary_text(row.label).w(px(72.)).flex_none();
        let row = kit::h_flex().h(row_height).flex_none().gap(XS);
        fields = fields.child(row.child(label).child(value));
    }
    if height == px(0.) {
        return (None, height);
    }
    let column = kit::v_flex().flex_none().children(type_row).child(fields);
    (Some(column.into_any_element()), height + XS)
}
