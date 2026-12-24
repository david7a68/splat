//! The type and the place fields of a card's note. World's reader makes each change.
use super::Subject;
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::world::{self, reader};
use crate::gui::theme::{Density, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::lookup::{ContentIndex, Item};
use crate::persistence::Campaign;
use crate::world::reader::{PickAct, ValueRow, ValueShown};
use crate::world::{Reader, edit};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    div, px,
};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct State {
    pub(super) reader: Option<Box<Reader>>,
    writes: splat_campaign::changes::FileWrites,
}

fn own(root: &mut SplatRoot) -> &mut Reader {
    let new = || Box::new(root.app.world_notes.reader());
    let state = &mut root.pages.canvas.active.properties;
    state.reader.get_or_insert_with(new)
}

/// The reader that makes the changes of the cards. It follows World's session and day.
fn reader<'a>(
    root: &'a mut SplatRoot,
    campaign: &Campaign,
    index: &std::sync::Arc<ContentIndex>,
    at: usize,
) -> &'a mut Reader {
    let world = &root.app.world_page.reader;
    let (played, day) = (world.played.clone(), world.day);
    let written = root.pages.canvas.active.properties.writes.changed();
    let reader = own(root);
    reader.follow_index(Some(campaign), Some(index), written);
    reader.open_item(&index.items[at]);
    (reader.played, reader.day) = (played, day);
    reader
}

fn choose(
    root: &mut SplatRoot,
    owner: &Subject,
    pick: impl FnOnce(&ContentIndex) -> Option<PickAct>,
) {
    let (Some((campaign, index)), Some(at)) =
        (world::world(root), super::resolved(root, &owner.card))
    else {
        return;
    };
    let item = &index.items[at];
    if Subject::new(root, &owner.card, &campaign, item) != *owner || !edit::editable(item, &index) {
        return;
    }
    if super::selected(root) != Some(owner.card.as_str()) {
        super::choose_card(root, &owner.card);
    }
    if let Some(pick) = pick(&index) {
        let reader = reader(root, &campaign, &index, at);
        reader.press_change("in");
        reader.pick(pick);
        let changed = std::mem::take(&mut reader.reload);
        root.app.world_page.reload.add(changed);
        root.pages.canvas.resume();
    }
}

pub(super) fn result(
    root: &mut SplatRoot,
    card: &str,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let (Some((campaign, index)), Some(at)) = (world::world(root), super::resolved(root, card))
    else {
        return Vec::new();
    };
    let item = &index.items[at];
    if !edit::editable(item, &index) || root.pages.canvas.active.properties.reader.is_none() {
        return Vec::new();
    }
    let reader = reader(root, &campaign, &index, at);
    let changed = std::mem::take(&mut reader.reload);
    let open = Some(item.entry.id);
    let acts = (reader.acts).shown(|owner| reader.shows_act(owner, open));
    let lines = kit::acts("canvas-place-result", acts, cx, own, |reader| {
        &mut reader.acts
    });
    root.app.world_page.reload.add(changed);
    lines
}

fn shown_value(value: ValueShown, index: &ContentIndex) -> (String, Option<Uuid>) {
    let words = match value {
        ValueShown::Link(at, name) => return (name, Some(index.items[at].entry.id)),
        ValueShown::Groups(groups) => {
            let names = groups.into_iter().map(|(name, target)| match target {
                Some(_) => name,
                None => format!("{} {name}", crate::gui::icons::WARN),
            });
            names.collect::<Vec<_>>().join(", ")
        }
        ValueShown::NotSet => "Set place".to_owned(),
        ValueShown::NotRead => "Not read".to_owned(),
        ValueShown::Missing(name) => {
            format!("{} {name} · Not found", crate::gui::icons::WARN)
        }
        ValueShown::Words(words) | ValueShown::PlaceChoices(words) => words,
        ValueShown::Relationships(all) => {
            let names = all.iter().map(crate::world::Related::title);
            names.collect::<Vec<_>>().join(", ")
        }
    };
    (words, None)
}

fn place_picker(
    owner: Subject,
    (words, chosen, unset): (String, Option<Uuid>, bool),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = owner.file.id();
    let name = format!(
        "canvas-place-{}-{}-{}-{id}",
        owner.campaign, owner.board, owner.card
    );
    let choices = reader::place_choices(id);
    let id = ElementId::Name(name.into());
    let picker = kit::Picker::new(id.clone(), "Change Place", choices, cx);
    let picker = if unset {
        let set = kit::Button::quiet((id, "set"), words.clone()).density(Density::Read);
        picker.on_value(div(), set)
    } else {
        picker.one_line().density(Density::Read)
    };
    picker
        .chosen(words, chosen)
        .search_name("Find a location")
        .removal((!unset).then_some("Clear value"))
        .on_pick(move |root, pick, _, cx| {
            cx.notify();
            choose(root, &owner, |index| match pick {
                kit::Pick::Row(to) => index.position(to).map(PickAct::Match),
                kit::Pick::Clear => Some(PickAct::Clear),
                kit::Pick::Create(_) => None,
            });
            kit::Answer::Took
        })
        .into_any_element()
}

fn rows(root: &SplatRoot, item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
    if !edit::editable(item, index) {
        return Vec::new();
    }
    let mut rows = root.app.world_page.reader.value_rows(item, index);
    rows.retain(|row| match row.key {
        "in" => true,
        "home" | "part_of" => !matches!(row.value, ValueShown::NotSet),
        _ => false,
    });
    rows
}

fn rows_height(rows: &[ValueRow], typed: bool) -> Pixels {
    let line = Density::Read.control();
    let heights = rows.iter().map(|row| match row.key {
        // An empty Place stands beside the type.
        "in" if typed && matches!(row.value, ValueShown::NotSet) => px(0.),
        "in" => line,
        _ => Type::Small.line_px(),
    });
    let height = heights.sum::<Pixels>() + if typed { line } else { px(0.) };
    if height > px(0.) { height + XS } else { height }
}

/// The room that the type and the place fields take above the words.
pub(super) fn height(root: &SplatRoot, item: &Item, index: &ContentIndex) -> Pixels {
    let typed = super::note::type_name(item).is_some();
    rows_height(&rows(root, item, index), typed)
}

pub(super) fn render(
    root: &mut SplatRoot,
    card: &str,
    kind: Option<String>,
    active: bool,
    cx: &mut Context<SplatRoot>,
) -> (Option<AnyElement>, Pixels) {
    let line = Density::Read.control();
    let typed = kind.is_some();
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
    let rows = rows(root, item, &index);
    let height = rows_height(&rows, typed);
    for row in rows {
        let place = row.key == "in";
        let unset = matches!(row.value, ValueShown::NotSet);
        let change = place && !super::connect_mode(root) && (active || !unset);
        if unset && !change {
            // Keep the same room for the picker when there is no type beside it.
            if type_row.is_none() {
                fields = fields.child(kit::gap(line));
            }
            continue;
        }
        let (words, chosen) = shown_value(row.value, &index);
        let value = if change {
            let owner = Subject::new(root, card, &campaign, item);
            place_picker(owner, (words, chosen, unset), cx)
        } else {
            kit::text::one_line(Type::Small, colors().text, words.clone())
                .id(ElementId::Name(format!("canvas-{card}-{}", row.key).into()))
                .with_tooltip(words)
                .into_any_element()
        };
        let value = div().min_w_0().flex_1().child(value);
        let value = if change {
            kit::row_control(value)
        } else {
            value
        };
        if unset && let Some(kind) = type_row.take() {
            type_row = Some(kind.child(value));
            continue;
        }
        let row_height = if place { line } else { Type::Small.line_px() };
        let label = kit::secondary_text(row.label).w(px(72.)).flex_none();
        let row = kit::h_flex().h(row_height).flex_none().gap(XS);
        fields = fields.child(row.child(label).child(value));
    }
    if height == px(0.) {
        return (None, height);
    }
    let column = kit::v_flex().flex_none().children(type_row).child(fields);
    (Some(column.into_any_element()), height)
}
