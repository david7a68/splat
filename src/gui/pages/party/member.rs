//! A party member's note in a reader: the numbers that the Party page has now and
//! where they come from, then the sheet.
use super::{bar, sheet};
use crate::gui::theme::{READER_MEASURE, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled};
use splat_party::party_bar::known;
use uuid::Uuid;

/// The class and level, under a member's name.
pub(crate) fn line(root: &SplatRoot, note: Uuid) -> Option<String> {
    let party = &root.app.party;
    let (at, id) = party.member_of(note)?;
    if let Some(member) = party.made_by_hand(at) {
        let (class, level) = (&member.facts.class, member.facts.level);
        return Some(splat_party_page::classes_and_level(class, level));
    }
    party.sheet(&id).map(splat_party_page::class_line)
}

/// The catalogue sorts by the saved value, even when a fight replaces it.
pub(crate) fn armor(root: &SplatRoot, note: &crate::library::Note) -> Option<String> {
    let entry = note.entry.as_ref()?;
    if !matches!(note.owner, crate::library::Owner::Campaign(_))
        || !crate::encounter_run::party_member(entry)
    {
        return None;
    }
    let row = root.pages.party.fight.get(&entry.id)?;
    let saved = entry.fields.stat("armor_class");
    if row.armor_class == saved || root.app.party.member_of(entry.id).is_none() {
        return None;
    }
    Some(format!(
        "Fight AC {} · Saved AC {}",
        known(row.armor_class),
        known(saved)
    ))
}

/// The summary of a name match follows play, even while the query stays the same.
pub(crate) fn result(root: &SplatRoot, item: &crate::lookup::Item) -> Option<String> {
    if item.folder != crate::lookup::Folder::Campaign
        || !crate::encounter_run::party_member(&item.entry)
    {
        return None;
    }
    let (at, _) = root.app.party.member_of(item.entry.id)?;
    let party = super::glances(root);
    let glance = party.get(at)?;
    let ac = if root.app.party.in_fight(item.entry.id) {
        "Fight AC"
    } else {
        "AC"
    };
    Some(format!("{ac} {} · {}", known(glance.ac), glance.hp_line()))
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
    let from = std::iter::once(from)
        .chain(glance.separate_temp())
        .chain(bar::sheet_source(party, glance));
    let conditions = super::conditions(root, note, record).into_iter();
    let condition = |line| kit::text(Type::Small, colors().participant.condition, line);
    let conditions = conditions.map(condition);
    let by_hand = party.made_by_hand(at).map(|member| {
        let fight = root.pages.party.fight.get(&note);
        let initiative = fight.map_or(member.facts.initiative, |row| row.initiative_bonus);
        let initiative = initiative.map(crate::design::signed);
        let initiative = initiative.unwrap_or_else(|| known(None));
        let investigation = known(member.facts.investigation);
        kit::secondary_text(format!(
            "Initiative {initiative} · Passive Investigation {investigation}"
        ))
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
        .child(sheet::comparisons(hp, numbers, None))
        .child(kit::secondary_text(from))
        .children(conditions)
        .children(by_hand)
        .children(record.map(|record| sheet::below(root, record, host, room, cx).pt(S)));
    Some(Member {
        numbers: numbers.into_any_element(),
        hp: glance.hp_line(),
    })
}
