//! The party's rest in a menu, and a rest's question and result in the footer of the view that
//! asked (`crate::rests`).
use crate::design::Tone;
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::{AskedIn, Rest, Who};
use gpui::{AnyElement, App, ClickEvent, Context, IntoElement, SharedString, Window};
use splat_party::combat_sync::CombatSync;

const DICE_NEED_SYNC: &str = "Turn on Combat sync in Party to choose Hit Dice.";

/// The party's two rests. Each says where it goes, or why it cannot go. The reason needs each
/// sheet, so a closed menu has no items.
pub(crate) fn menu<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    menu: kit::MenuButton,
    root: &mut SplatRoot,
    (window, cx): (&Window, &Context<SplatRoot>),
    take: impl Fn(Rest) -> F,
) -> kit::MenuButton {
    if !menu.is_open(window, cx) {
        return menu;
    }
    let app = &mut root.app;
    let blocked = app.rest_blocker(&Who::Party);
    let sends = app.rest_on_sheets(&Who::Party);
    let menu = Rest::BOTH.into_iter().fold(menu, |menu, rest| {
        let item = kit::MenuItem::new(rest.party_label(sends))
            .icon(rest.icon())
            .detail(app.party_rest_goes())
            .blocked(blocked.clone());
        menu.item(item.on_click(take(rest)))
    });
    match crate::gui::pages::sessions::planner::play_item(root, cx).filter(|_| blocked.is_some()) {
        Some(play) => menu.item(play),
        None => menu,
    }
}

pub(super) fn button(
    root: &mut SplatRoot,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let button = kit::Button::quiet("party-rest-button", "Rest")
        .name("Rest party")
        .hint("Rest party")
        .icon(icons::LONG_REST);
    let button = kit::MenuButton::new("party-rest", button);
    menu(button, root, (window, cx), |rest| {
        kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.ask_rest(rest, Who::Party, AskedIn::Party);
        })
    })
}

pub(crate) fn lines(
    root: &SplatRoot,
    asked_in: &AskedIn,
    scope: &kit::PaneStop,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let id = |part: &str| SharedString::from(format!("{}-rest-{part}", scope.name()));
    let mut lines = Vec::new();
    if let Some(ask) = root.app.rests.asked(asked_in) {
        let cancel = kit::Button::secondary(id("cancel"), "Cancel")
            .on_click(kit::clicked(cx, |root| root.app.rests.cancel()));
        let words = ask.refused.clone().unwrap_or_else(|| ask.words());
        let message = |tone| kit::Message::new(tone, words).action(cancel);
        let message = if ask.refused.is_some() {
            message(Tone::Warning)
        } else {
            let mut message = message(Tone::Info);
            if ask.rest == Rest::Short && ask.who != Who::Party {
                let off = (!root.app.party.combat_sync()).then_some(DICE_NEED_SYNC);
                message = message.action(
                    kit::Button::secondary(id("dice"), "Choose Hit Dice…")
                        .blocked(off)
                        .on_click(cx.listener(|root, _, _, cx| answer(root, true, cx))),
                );
            }
            message.action(
                kit::Button::destructive(id("take"), ask.rest.take())
                    .no_return()
                    .on_click(cx.listener(|root, _, _, cx| answer(root, false, cx))),
            )
        };
        lines.push(message.into_any_element());
    }
    let said = root.app.rest_said(asked_in);
    if let Some((_, why)) = said.undo_refused {
        lines.push(kit::Message::new(Tone::Warning, why).into_any_element());
    }
    if let Some((receipt, words)) = said.words {
        let order = said.undo.as_ref().map_or(receipt, |(order, _)| *order);
        kit::results::report(
            cx,
            order,
            || {
                let mut message = kit::Message::new(Tone::Success, words);
                if let Some((_, undo)) = said.undo {
                    let button = kit::Button::quiet(id("undo"), "Undo")
                        .name(undo.clone())
                        .hint(undo);
                    let press = kit::on_act(cx, |root: &mut SplatRoot| root.app.undo_rest());
                    message = message.action(kit::undo_button(button, press));
                }
                message
            },
            false,
        );
    }
    let fault = |part, order, words: String, hint: String| {
        let dismiss = kit::IconButton::new(part, icons::CLOSE, "Dismiss this message")
            .hint(hint)
            .on_click(kit::clicked(cx, move |root| {
                root.app.dismiss_rest_fault(order)
            }));
        kit::Message::new(Tone::Error, words)
            .dismiss(dismiss)
            .into_any_element()
    };
    if let Some((order, why)) = said.not_ticked {
        lines.push(fault(
            id("dismiss"),
            order,
            why,
            "Dismiss the plan message".into(),
        ));
    }
    for refusal in root.app.rest_refusals(asked_in) {
        let part = id(&format!("dismiss-{}", refusal.id.number()));
        let hint = format!("Dismiss the rest message for {}", refusal.name);
        lines.push(fault(part, refusal.id, refusal.words.clone(), hint));
    }
    lines
}

fn answer(root: &mut SplatRoot, choose_dice: bool, cx: &mut Context<SplatRoot>) {
    let ctx = root.ctx.clone();
    if let Some(id) = root.app.answer_rest(choose_dice, &ctx) {
        super::open_member(root, id.clone(), cx);
        if root.app.party.selected_sheet() == Some(id.as_str()) {
            root.pages.party.dice_for = root.app.party.selected_owner();
        }
    }
    cx.notify();
}

/// The Hit Dice that the DM chose to spend open on the sheet, after the read that its editor waits
/// for. The wait ends when the DM leaves the sheet, opens the unsent changes in its place or turns
/// Combat sync off.
pub(super) fn open_dice(root: &mut SplatRoot) {
    let Some(owner) = root.pages.party.dice_for else {
        return;
    };
    let here = root.app.page == crate::Page::Party
        && root.app.party_sheet_open
        && !root.pages.party.reviewing
        && root.app.party.combat_sync()
        && root.app.party.selected_owner() == Some(owner);
    let ready = |sync: &CombatSync| sync.ready() && !sync.busy();
    if here && !root.app.party.combat().is_some_and(ready) {
        return;
    }
    root.pages.party.dice_for = None;
    if here {
        super::sync_editor::Host::Party(owner).open_form(root, |sync| sync.open_rest(false));
    }
}
