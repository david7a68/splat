//! This review does not need a live sheet, a roster entry or even a campaign link.
use super::{SplatRoot, kit};
use crate::gui::theme::{L, READER_MEASURE, S, Type, XS, colors};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled};
use splat_party::party::{SheetOwner, SheetStep};

#[derive(Default, PartialEq)]
pub(super) enum Review {
    #[default]
    Closed,
    Open,
    Discard(SheetOwner),
}

pub(super) fn pane(
    root: &SplatRoot,
    header: &super::PartyHeader,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut changes = kit::v_flex().gap(L).pt(S).max_w(READER_MEASURE);
    let mut refresh = header.refresh;
    let mut start = true;
    for sheet in root.app.party.pending_sheets() {
        let owner = sheet.owner;
        let id = |part| {
            ElementId::Name(
                format!("party-review-{part}-{}-{}", owner.campaign, owner.character).into(),
            )
        };
        let can_open = root.app.party.can_open(owner);
        let mut row = kit::v_flex()
            .gap(XS)
            .child(kit::text(Type::Heading, colors().text, sheet.name.clone()))
            .children(sheet.values.into_iter().map(kit::body_text))
            .child(kit::help(sheet.advice));
        let mut actions = kit::wrapping_row().gap(S);
        // Refresh and Start apply to the whole party, so offer each only once.
        match sheet.step {
            SheetStep::Link => {
                actions = actions.child(
                    kit::Button::secondary(id("link"), "Open Link and folder").on_click(
                        kit::clicked(cx, |root| root.app.party_page.wants_link_page = true),
                    ),
                );
            }
            SheetStep::Start if std::mem::take(&mut start) => {
                actions = actions.child(
                    kit::Button::secondary(id("start"), "Turn on Combat sync").on_click(
                        kit::clicked(cx, move |root| {
                            if root.app.party.can_open(owner) {
                                root.app.party.request_combat_sync(true);
                            }
                        }),
                    ),
                );
            }
            SheetStep::Refresh if std::mem::take(&mut refresh) => {
                actions = actions.child(super::refresh_party(header, cx));
            }
            _ => {}
        }
        if can_open {
            actions = actions.child(
                kit::Button::secondary(id("open"), "Open Sync")
                    .name(format!("Open Sync for {}", sheet.name))
                    .on_click(cx.listener(move |root, _, _, cx| {
                        if root.app.party.can_open(owner) {
                            super::open_member(root, owner.character.to_string(), cx);
                            root.app.party.wants_combat_sync =
                                root.app.party.by_hand.form.is_none();
                        }
                    })),
            );
        }
        if root.app.party.can_discard(owner) {
            if root.pages.party.review == Review::Discard(owner) {
                row = row.child(kit::Message::new(kit::Tone::Warning,
                    format!("Discard the unsent sheet changes for {}? You cannot undo this. Check the sheet for changes already sent.",sheet.name))
                    .actions_under()
                    .action(kit::Button::secondary(id("keep"), "Keep changes")
                        .on_click(kit::clicked(cx, |root| root.pages.party.review = Review::Open)))
                    .destructive(kit::Button::destructive(id("confirm"), "Discard changes")
                        .on_click(kit::clicked(cx, move |root| {
                            if root.pages.party.review == Review::Discard(owner) {
                                root.app.party.discard_edits(owner);
                                root.pages.party.review = Review::Open;
                            }
                        }))));
            } else {
                actions = actions.child(
                    kit::Button::secondary(id("discard"), "Discard…")
                        .name(format!("Discard changes to {}", sheet.name))
                        .on_click(kit::clicked(cx, move |root| {
                            root.pages.party.review = Review::Discard(owner)
                        })),
                );
            }
        }
        changes = changes.child(row.child(actions));
    }
    kit::v_flex()
        .size_full()
        .child(
            kit::wrapping_row()
                .gap(S)
                .child(
                    kit::Button::quiet("party-review-back", "Party")
                        .name("Back to the party")
                        .icon(super::icons::HISTORY_BACK)
                        .line_start()
                        .on_click(kit::clicked(cx, |root| {
                            root.pages.party.review = Review::Closed
                        })),
                )
                .children(refresh.then(|| super::refresh_party(header, cx)))
                .children(header.connect.then(|| {
                    kit::Link::new("party-review-connect", "Connect D&D Beyond").on_click(
                        kit::clicked(cx, |root| {
                            root.app.party_page.wants_settings = true;
                        }),
                    )
                })),
        )
        .child(kit::text(
            Type::Section,
            colors().text,
            splat_party::combat_sync::UNSENT_SHEET_CHANGES,
        ))
        .child(kit::scroll_column("party-review-scroll", changes))
        .into_any_element()
}
