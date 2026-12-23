//! A party member's note in Lookup and in a pin: the numbers that the Party page has now and
//! where they come from, then the sheet.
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
    let (at, id) = party.member_of(note)?;
    if let Some(member) = party.made_by_hand(at) {
        let (class, level) = (&member.facts.class, member.facts.level);
        return Some(splat_party_page::classes_and_level(class, level));
    }
    let record = party.sheet(&id)?;
    let roll = RollSource::sheet_preview(&root.ctx, record).map(|roll| roll.total);
    Some(roll.unwrap_or_else(|| splat_party_page::class_line(record)))
}

/// The lines that a tile has while the DM arranges the grid.
pub(crate) fn preview(root: &SplatRoot, note: Uuid) -> Option<Vec<String>> {
    let (at, _) = root.app.party.member_of(note)?;
    Some(super::glances(root).get(at)?.facts())
}

pub(crate) struct Member {
    pub numbers: AnyElement,
    /// The present HP and its source, for a note whose own numbers are old.
    pub hp: String,
}

/// `room` is the width of the pane. A reader keeps its text to the reading measure.
pub(crate) fn shown(
    root: &SplatRoot,
    note: Uuid,
    host: &sheet::Host,
    room: Pixels,
    cx: &Context<SplatRoot>,
) -> Option<Member> {
    let party = &root.app.party;
    let (at, id) = party.member_of(note)?;
    let glances = super::glances(root);
    let glance = glances.get(at)?;
    let (record, room) = (party.sheet(&id), room.min(READER_MEASURE));
    let from = glance.hp_source();
    let from = from.map_or_else(|| "HP is the maximum".into(), |from| format!("HP {from}"));
    let from = std::iter::once(from).chain(bar::sheet_source(party, glance));
    let conditions = super::conditions(root, note, record).into_iter();
    let key = format!("{}-member", host.key());
    let condition = |line| kit::text(Type::Small, colors().participant.condition, line);
    let conditions = conditions.map(|line| host.words(&key, line, condition));
    let by_hand = party.made_by_hand(at).map(|member| {
        let initiative = member.facts.initiative.map(crate::design::signed);
        let initiative = initiative.unwrap_or_else(|| known(None));
        let investigation = known(member.facts.investigation);
        let words = format!("Initiative {initiative} · Passive Investigation {investigation}");
        host.words(&key, words, kit::secondary_text)
    });
    let hp = (glance.hp, glance.max_hp, glance.temp);
    let numbers = [
        glance.ac,
        glance.perception,
        glance.insight,
        glance.spell_dc,
    ];
    let from = from.collect::<Vec<_>>().join(" · ");
    let numbers = kit::v_flex()
        .gap(XS)
        .child(sheet::comparisons(host, hp, numbers))
        .child(host.words(&key, from, kit::secondary_text))
        .children(conditions)
        .children(by_hand)
        .children(record.map(|record| sheet::below(root, record, host, room, cx).pt(S)));
    Some(Member {
        numbers: numbers.into_any_element(),
        hp: glance.facts().swap_remove(0),
    })
}
