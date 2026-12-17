//! A small World reader for the selected card. It shares the window's drafts
//! and uses World's checked picker and Undo, without opening a note on another page.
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
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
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
    let reader = state
        .reader
        .get_or_insert_with(|| Box::new(root.app.world_notes.reader()));
    if state.writes.changed() {
        reader.end_superseded();
    }
    reader.open_item(item);
    reader.check_disk(index, Some(campaign));
    reader
}

fn editing(root: &SplatRoot, id: Uuid, campaign: &Campaign) -> bool {
    root.app.world_page.reader.editing(id, campaign) || root.app.lookup.reader.editing(id, campaign)
}

/// Re-resolve the placement and the note on a press. A switch of canvas,
/// campaign, selection or file must never redirect a pick or an Undo.
fn act(
    root: &mut SplatRoot,
    owner: &Subject,
    apply: impl FnOnce(&mut Reader, &Item, &ContentIndex, &Campaign) -> Option<Nav>,
) -> kit::Answer {
    let Some((campaign, index)) = world::world(root) else {
        return kit::Answer::Took;
    };
    let Some(at) = super::resolved(root, &owner.card) else {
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
    reader.played = played;
    reader.day = day;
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
    kit::messages::lines(
        "canvas-place-result",
        scope,
        lines,
        kit::messages::handler(cx, move |root, press, _, cx| {
            if super::selected(root) != Some(owner.card.as_str()) {
                return;
            }
            act(root, &owner, |reader, item, _, campaign| {
                reader
                    .footer_press(press, Some(item.entry.id), campaign, None)
                    .0
            });
            cx.notify();
        }),
    )
}

pub(super) fn render(
    root: &mut SplatRoot,
    card: &str,
    kind: Option<String>,
    active: bool,
    cx: &mut Context<SplatRoot>,
) -> (Option<AnyElement>, gpui::Pixels) {
    let mut type_row = kind.map(|kind| {
        kit::h_flex()
            .min_w_0()
            .gap(XS)
            .h(Density::Read.control())
            .flex_none()
            .child(kit::secondary_text(kind).min_w_0().truncate())
    });
    let mut height = if type_row.is_some() {
        Density::Read.control()
    } else {
        gpui::Pixels::ZERO
    };
    let mut fields = kit::v_flex().flex_none().min_w_0();
    let (Some((campaign, index)), Some(at)) = (world::world(root), super::resolved(root, card))
    else {
        return (None, gpui::Pixels::ZERO);
    };
    let item = &index.items[at];
    let id = item.entry.id;
    let values =
        edit::editable(item, &index).then(|| root.app.world_page.reader.value_rows(item, &index));
    for row in values.into_iter().flatten() {
        if !matches!(row.key, "in" | "home" | "part_of") {
            continue;
        }
        let place = row.key == "in";
        let unset = matches!(row.value, ValueShown::NotSet);
        let change = place && !super::connect_mode(root) && (active || !unset);
        let (words, key) = match row.value {
            ValueShown::Link(at, name) => (name, Some(index.items[at].entry.id)),
            ValueShown::Groups(groups) => (
                groups
                    .into_iter()
                    .map(|(name, target)| {
                        if target.is_some() {
                            name
                        } else {
                            missing_text(&name)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                None,
            ),
            ValueShown::NotSet if !place => continue,
            ValueShown::NotSet if !change => ("Not set".to_owned(), None),
            ValueShown::NotSet => ("Choose a place".to_owned(), None),
            ValueShown::NotRead => ("Not read".to_owned(), None),
            ValueShown::Missing(name) => {
                (format!("{}{NOT_FOUND_WORDS}", missing_text(&name)), None)
            }
            ValueShown::Words(words) | ValueShown::PlaceChoices(words) => (words, None),
        };
        let value = if change {
            let owner = Subject::new(root, card, &campaign, item);
            kit::Picker::new(
                ElementId::Name(
                    format!("canvas-place-{}-{}-{card}-{id}", campaign.id, owner.board).into(),
                ),
                "Change Place",
                reader::place_choices(id),
                cx,
            )
            .one_line()
            .density(Density::Read)
            .chosen(words, key)
            .search_name("Find a location")
            .clear("Clear value")
            .blocked(editing(root, id, &campaign).then(|| FINISH_FIELD_EDIT.as_str().to_owned()))
            .on_pick(move |root, pick, _, cx| {
                if let kit::Pick::Row(to) = &pick
                    && let Some(index) = root.app.lookup.index()
                    && let Some(at) = index.position(*to)
                    && index.items[at].entry.kind != "world"
                {
                    return kit::Answer::Refused(reader::NEEDS_TYPE.into());
                }
                let answer = act(root, &owner, |reader, item, index, campaign| {
                    let pick = match pick {
                        kit::Pick::Row(to) => PickAct::Match(index.position(to)?),
                        kit::Pick::Clear => PickAct::Clear,
                        kit::Pick::Create(_) => return None,
                    };
                    reader.press_change("in", item);
                    reader.pick_and_change(pick, item, index, campaign)
                });
                cx.notify();
                answer
            })
            .into_any_element()
        } else {
            kit::text::one_line(Type::Small, colors().text, words.clone())
                .id(ElementId::Name(format!("canvas-{card}-{}", row.key).into()))
                .with_tooltip(words)
                .into_any_element()
        };
        if unset && let Some(kind) = type_row.take() {
            type_row = Some(kind.child(div().min_w_0().flex_1().child(value)));
            continue;
        }
        // Keep the prose in place when selection or targeting toggles the picker.
        let row_height = if place {
            Density::Read.control()
        } else {
            Type::Small.line_px()
        };
        height += row_height;
        fields = fields.child(
            kit::h_flex()
                .h(row_height)
                .flex_none()
                .gap(XS)
                .child(kit::secondary_text(row.label).w(px(72.)).flex_none())
                .child(div().min_w_0().flex_1().child(value)),
        );
    }
    if height == gpui::Pixels::ZERO {
        (None, height)
    } else {
        (
            Some(
                kit::v_flex()
                    .flex_none()
                    .children(type_row)
                    .child(fields)
                    .into_any_element(),
            ),
            height + XS,
        )
    }
}
