//! A rest's question and its result, in the footer of the view that asked (`crate::rests`).
use crate::design::Tone;
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::{AskedIn, Rest, Who};
use gpui::{AnyElement, Context, IntoElement, SharedString};

pub(crate) fn lines(
    root: &SplatRoot,
    asked_in: &AskedIn,
    scope: &kit::PaneStop,
    cx: &Context<SplatRoot>,
) -> Vec<(String, AnyElement)> {
    let id = |part: &str| SharedString::from(format!("{}-rest-{part}", scope.name()));
    let mut lines = Vec::new();
    if let Some(ask) = root.app.rests.asked(asked_in) {
        let words = ask.words();
        let cancel = kit::Button::secondary(id("cancel"), "Cancel")
            .on_click(kit::clicked(cx, |root| root.app.rests.cancel()));
        let take = kit::Button::destructive(id("take"), ask.rest.take())
            .on_click(cx.listener(|root, _, _, cx| answer(root, false, cx)));
        let mut message = kit::Message::new(Tone::Info, words.clone()).action(cancel);
        if ask.rest == Rest::Short && ask.who != Who::Party {
            message = message.action(
                kit::Button::secondary(id("dice"), "Choose Hit Dice…")
                    .on_click(cx.listener(|root, _, _, cx| answer(root, true, cx))),
            );
        }
        lines.push((words, message.action(take).into_any_element()));
    }
    let said = root.app.rest_said(asked_in);
    if let Some((_, why)) = said.refused {
        let message = kit::Message::new(Tone::Warning, why.clone());
        lines.push((why, message.into_any_element()));
    }
    if let Some(words) = said.words {
        let mut message = kit::Message::new(Tone::Success, words.clone());
        if let Some((_, undo)) = said.undo {
            let button = kit::Button::quiet(id("undo"), "Undo")
                .name(undo.clone())
                .hint(undo);
            let press = kit::on_act(cx, |root: &mut SplatRoot| root.app.undo_rest());
            message = message.action(kit::undo_button(button, press));
        }
        lines.push((words, message.into_any_element()));
    }
    if let Some(fault) = said.fault {
        let dismiss = kit::IconButton::new(id("dismiss"), icons::CLOSE, "Dismiss this message")
            .on_click(kit::clicked(cx, |root| root.app.rests.dismiss_fault()));
        let message = kit::Message::new(Tone::Error, fault.clone()).dismiss(dismiss);
        lines.push((fault, message.into_any_element()));
    }
    lines
}

fn answer(root: &mut SplatRoot, choose_dice: bool, cx: &mut Context<SplatRoot>) {
    let ctx = root.ctx.clone();
    if let Some(id) = root.app.answer_rest(choose_dice, &ctx) {
        super::open_member(root, id.clone(), cx);
        if root.app.party.selected_sheet() == Some(id.as_str()) {
            super::show_sync(root);
            let owner = root.app.party.selected_owner();
            if let Some(sync) = owner.and_then(|owner| root.app.party.editor_mut(owner)) {
                sync.open_rest(false);
            }
        }
    }
    cx.notify();
}
