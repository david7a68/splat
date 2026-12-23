//! A party member's note in Lookup and in a pin: the numbers that the Party page has now and
//! where they come from, then the sheet. No reader prints the HP that a note holds.
use super::{bar, sheet};
use crate::gui::theme::{READER_MEASURE, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::rolls::RollSource;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled};
use splat_party::party_bar::known;
use uuid::Uuid;

/// The words under a member's name: the last roll from the sheet, else the class and level.
pub(crate) fn line(root: &SplatRoot, note: Uuid) -> Option<String> {
    let party = &root.app.party;
    if let Some(member) = party.by_hand.member(note) {
        let (class, level) = (&member.facts.class, member.facts.level);
        return Some(splat_party_page::classes_and_level(class, level));
    }
    let record = party.sheet(&party.member_of(note)?)?;
    let roll = RollSource::sheet_preview(&root.ctx, record).map(|roll| roll.total);
    Some(roll.unwrap_or_else(|| splat_party_page::class_line(record)))
}

/// The lines that a tile has while the DM arranges the grid.
pub(crate) fn preview(root: &SplatRoot, note: Uuid) -> Option<Vec<String>> {
    let id = root.app.party.member_of(note)?;
    let glances = super::glances(root);
    Some(glances.iter().find(|glance| glance.id == id)?.facts())
}

/// `room` is the width of the pane. A reader keeps its text to the reading measure.
pub(crate) fn shown(
    root: &SplatRoot,
    note: Uuid,
    host: &sheet::Host,
    room: Pixels,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let id = root.app.party.member_of(note)?;
    let party = &root.app.party;
    let glances = super::glances(root);
    let glance = glances.iter().find(|glance| glance.id == id)?;
    let (record, room) = (party.sheet(&id), room.min(READER_MEASURE));
    let from = glance.hp_source();
    let from = from.map_or_else(|| "HP is the maximum".into(), |from| format!("HP {from}"));
    let from = std::iter::once(from).chain(bar::sheet_source(party, glance));
    let conditions = super::conditions(root, note, record).into_iter();
    let conditions =
        conditions.map(|line| kit::text(Type::Small, colors().participant.condition, line));
    let by_hand = party.by_hand.member(note).map(|member| {
        let initiative = member.facts.initiative.map(crate::design::signed);
        let initiative = initiative.unwrap_or_else(|| known(None));
        let investigation = known(member.facts.investigation);
        let words = format!("Initiative {initiative} · Passive Investigation {investigation}");
        kit::secondary_text(words)
    });
    let hp = (glance.hp, glance.max_hp, glance.temp);
    let numbers = [
        glance.ac,
        glance.perception,
        glance.insight,
        glance.spell_dc,
    ];
    let numbers = kit::v_flex()
        .gap(XS)
        .child(sheet::comparisons(hp, numbers))
        .child(kit::secondary_text(from.collect::<Vec<_>>().join(" · ")))
        .children(conditions)
        .children(by_hand)
        .children(record.map(|record| sheet::below(root, record, host, room, cx).pt(S)));
    Some(numbers.into_any_element())
}
