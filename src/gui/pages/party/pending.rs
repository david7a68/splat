//! The review of unsent sheet changes. It needs no live sheet, roster entry or campaign link.
use super::{SplatRoot, kit};
use crate::gui::theme::{L, READER_MEASURE, S, Type, XS, colors};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled};
use splat_party::party::SheetStep;

pub(super) fn pane(
    root: &SplatRoot,
    header: &super::PartyHeader,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let party = &root.app.party;
    let mut changes = kit::v_flex().gap(L).pt(S).max_w(READER_MEASURE);
    let mut start = None;
    let mut link = false;
    for sheet in party.pending_sheets() {
        let owner = sheet.owner;
        let id = |part| {
            let id = format!("party-review-{part}-{}-{}", owner.campaign, owner.character);
            ElementId::Name(id.into())
        };
        let open = party.can_open(owner).then(|| {
            kit::Button::secondary(id("open"), "Open Sync")
                .name(format!("Open Sync for {}", sheet.name))
                .on_click(cx.listener(move |root, _, _, cx| {
                    if root.app.party.can_open(owner) {
                        super::open_member(root, owner.character.to_string(), cx);
                        let party = &mut root.app.party;
                        party.wants_combat_sync = party.by_hand.form.is_none();
                    }
                }))
        });
        let discard = party.can_discard(owner).then(|| {
            kit::Button::secondary(id("discard"), "Discard")
                .name(format!("Discard changes to {}", sheet.name))
                .on_click(kit::clicked(cx, move |root| {
                    root.app.party.discard_edits(owner)
                }))
        });
        let advice = match sheet.step {
            SheetStep::Start => {
                start = Some((owner, sheet.advice));
                None
            }
            step => {
                link |= matches!(step, SheetStep::Link);
                Some(kit::help(sheet.advice))
            }
        };
        changes = changes.child(
            kit::v_flex()
                .gap(XS)
                .child(kit::text(Type::Heading, colors().text, sheet.name))
                .children(sheet.values.into_iter().map(kit::body_text))
                .children(advice)
                .child(kit::button::flush_line(open.into_iter().chain(discard))),
        );
    }
    let back = kit::Button::quiet("party-review-back", "Party")
        .name("Back to the party")
        .icon(super::icons::HISTORY_BACK)
        .on_click(kit::clicked(cx, |root| root.pages.party.reviewing = false));
    let turn_on = start.map(|(owner, _)| {
        let turn_on = move |root: &mut SplatRoot| {
            if root.app.party.can_open(owner) {
                root.app.party.request_combat_sync(true);
            }
        };
        kit::Button::secondary("party-review-start", "Turn on Combat sync")
            .on_click(kit::clicked(cx, turn_on))
    });
    let connect = header
        .connect
        .then(|| super::connect("party-review-connect", cx));
    let title = splat_party::combat_sync::UNSENT_SHEET_CHANGES;
    kit::v_flex()
        .size_full()
        .child(
            kit::button::inset_toolbar(back)
                .flex_wrap()
                .children(header.refresh.then(|| super::refresh_party(header, cx)))
                .children(link.then(|| super::link_campaign(cx)))
                .children(turn_on)
                .children(connect),
        )
        .child(kit::text(Type::Section, colors().text, title))
        .children(start.map(|(_, advice)| kit::help(advice)))
        .child(kit::scroll_column("party-review-scroll", changes))
        .into_any_element()
}
