//! The tracker actions that the DM chose, as buttons with a digit key each.
use super::super::settings::{self, Value};
use super::super::tile::{self, Body, Room, View};
use crate::gui::pages::trackers::{self, measure};
use crate::gui::theme::{DIALOG_INSET, Density, L, S, Type, XS, XXL, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{QUICK_FULL, QUICK_MOST, TabKey};
use crate::trackers::ActionRef;
use crate::trackers::view::{Asked, QuickAction};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window, div};

pub(crate) const NONE_CHOSEN: &str = "No quick actions chosen";

fn more_line(chosen: usize) -> Option<String> {
    let more = chosen.checked_sub(QUICK_MOST + 1)? + 1;
    let verb = if more == 1 { "is" } else { "are" };
    Some(format!("This tile shows nine. {more} more {verb} chosen."))
}

/// The action in play that a chosen one names.
fn resolve<'a>(root: &'a SplatRoot, chosen: &ActionRef) -> Option<&'a QuickAction> {
    let mut actions = root.app.trackers.quick_actions.iter();
    actions.find(|action| action.reference == *chosen)
}

pub(super) fn view(
    root: &mut SplatRoot,
    chosen: &[ActionRef],
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let key = &room.key;
    if chosen.is_empty() {
        let choose = (!room.arranging).then(|| settings::quick_button(key, cx).into_any_element());
        return View::empty(NONE_CHOSEN, choose);
    }
    if let Some(fault) = super::trackers_fault(root) {
        return fault;
    }
    let shown = &chosen[..chosen.len().min(QUICK_MOST)];
    let from = super::asked_in(key);
    let focus = !room.arranging && root.app.trackers.take_focus_asking(&from);
    let slots: Vec<_> = shown
        .iter()
        .map(|chosen| (chosen, resolve(root, chosen)))
        .collect();
    let words = |chosen: &ActionRef, action: Option<&QuickAction>| {
        let words = chosen.button_words(action.is_some_and(|action| action.asks));
        // Two trackers can name an action alike.
        let twin =
            |other: &ActionRef| other.tracker != chosen.tracker && other.label == chosen.label;
        match action.filter(|_| shown.iter().any(twin)) {
            Some(action) => format!("{} · {words}", action.tracker),
            None => words,
        }
    };
    if room.arranging {
        let labels = slots.into_iter().map(|(chosen, action)| {
            kit::text::one_line(Type::Body, colors().text, words(chosen, action))
        });
        let labels = kit::wrapping_row().gap(S).w_full().children(labels);
        return View::body(Body::Content(labels.into_any_element()));
    }
    let digits = root.pages.screen.tab_if(key);
    let digits = digits.is_some_and(|tab| tab.focus.contains_focused(window, cx));
    let asking = root.app.trackers.asking(&from);
    let mut wrong = Vec::new();
    let mut buttons: Vec<AnyElement> = Vec::new();
    for (n, (chosen, action)) in slots.into_iter().enumerate() {
        let words = words(chosen, action);
        let id = ElementId::Name(format!("screen-quick-{}-{n}", key.element_name()).into());
        let asked = asking.as_ref();
        let asked = asked.filter(|ask| matches!(&ask.asked, Asked::Amount(of) if of == chosen));
        if let Some(ask) = asked {
            let end = |keep: bool| {
                let from = from.clone();
                tile::on_act(key, cx, move |root, _, _| {
                    root.app.trackers.end_asking(&from, keep)
                })
            };
            let (typed, blurred) = (from.clone(), from.clone());
            let field = kit::TextField::new(id, ask.typed.to_owned())
                .focus(focus)
                .on_change(tile::on(key, cx, move |root, words: &str, _, _| {
                    root.app.trackers.set_typed(&typed, words);
                }))
                .on_enter(end(true))
                .on_escape(end(false))
                .on_blur(tile::on_act(key, cx, move |root, _, _| {
                    root.app.trackers.blur_asking(&blurred);
                }));
            let width = measure::amount_slot(window, &words).min(room.content_width());
            let label = words.strip_suffix('…').unwrap_or(&words);
            let field = trackers::amount_in_place(window, label, field, width, ask.invalid, focus);
            buttons.push(field);
            continue;
        }
        let Some(action) = action else {
            wrong.push(format!("“{words}” is not in play."));
            let words = format!("{words} (not in play)");
            let words = kit::text(Type::Body, colors().muted, words);
            let line = kit::h_flex().min_h(Density::Read.control()).child(words);
            buttons.push(line.into_any_element());
            continue;
        };
        let reserved = action.asks.then(|| measure::amount_slot(window, &words));
        let mut hint = format!("{words} ({})", n + 1);
        if let Some(effect) = &action.effects {
            hint = format!("{hint} · {effect}");
        }
        let button = kit::Button::secondary(id, words)
            .key_before(Some((n + 1).to_string()), digits)
            .density(Density::Read);
        let button = match room.content_width() < button.width(window) {
            true => button.compact(),
            false => button,
        };
        let (pressed, by) = (chosen.clone(), from.clone());
        let press = tile::on(key, cx, move |root, _, _, _| {
            root.app.trackers.press_quick(&pressed, &by);
        });
        buttons.push(trackers::quick_button(
            button.hint(hint).on_click(press),
            reserved,
        ));
    }
    let more = more_line(chosen.len()).map(|words| {
        let words = kit::secondary_text(words);
        kit::wrapping_row()
            .gap(S)
            .child(words)
            .child(settings::quick_button(key, cx))
    });
    let buttons = kit::wrapping_row()
        .items_start()
        .gap(S)
        .w_full()
        .children(buttons);
    let column = kit::v_flex().gap(S).w_full().child(buttons).children(more);
    let warning = match wrong.len() {
        0 | 1 => wrong.pop(),
        n => {
            let count = crate::design::count(n, "chosen action", "chosen actions");
            Some(format!("{count} cannot be pressed."))
        }
    };
    View {
        warning,
        ..View::body(Body::Content(column.into_any_element()))
    }
}

/// A digit presses its action.
pub(super) fn key(root: &mut SplatRoot, held: &TabKey, chosen: &[ActionRef], key: &str) -> bool {
    let Some(n) = key
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=QUICK_MOST).contains(n))
    else {
        return false;
    };
    if let Some(chosen) = chosen
        .get(n - 1)
        .filter(|chosen| resolve(root, chosen).is_some())
    {
        root.app
            .trackers
            .press_quick(chosen, &super::asked_in(held));
    }
    true
}

/// The actions in play as boxes, and the chosen ones in the order of their keys.
pub(in crate::gui::pages::screen) fn form(
    root: &SplatRoot,
    chosen: &[ActionRef],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let actions = &root.app.trackers.quick_actions;
    let mut boxes: Vec<(ActionRef, String, Option<String>)> = Vec::new();
    for action in actions.iter() {
        let words = action.reference.button_words(action.asks);
        let words = format!("{words} · {}", action.tracker);
        boxes.push((action.reference.clone(), words, action.effects.clone()));
    }
    for gone in chosen
        .iter()
        .filter(|chosen| resolve(root, chosen).is_none())
    {
        boxes.push((
            gone.clone(),
            format!("{} (not in play)", gone.words()),
            None,
        ));
    }
    let change = |act: Box<dyn Fn(&mut Vec<ActionRef>)>| {
        settings::on_draft(cx, move |value, _: &gpui::ClickEvent| {
            if let Value::Quick(chosen) = value {
                act(chosen);
            }
        })
    };
    let list = || kit::v_flex().gap(XS);
    let mut choices = list().child(kit::group_heading("Actions", 0, false));
    let mut keys = list().child(kit::group_heading("Key order", 0, false));
    for (slot, (action, words, effect)) in boxes.iter().enumerate() {
        let at = chosen.iter().position(|chosen| chosen == action);
        let toggled = action.clone();
        let toggle = change(Box::new(move |chosen| {
            match chosen.iter().position(|chosen| *chosen == toggled) {
                Some(at) => drop(chosen.remove(at)),
                None => chosen.push(toggled.clone()),
            }
        }));
        let full = at.is_none() && chosen.len() >= QUICK_MOST;
        let id = ElementId::Name(format!("screen-settings-quick-{slot}").into());
        let choice = kit::Checkbox::new(id, words.clone(), at.is_some())
            .blocked(full.then_some(QUICK_FULL))
            .on_click(toggle);
        choices = choices
            .child(choice)
            .children(effect.clone().map(kit::secondary_text));
    }
    for (at, action) in chosen.iter().take(QUICK_MOST).enumerate() {
        let Some(slot) = boxes.iter().position(|(other, ..)| other == action) else {
            continue;
        };
        let last = at + 1 == chosen.len().min(QUICK_MOST);
        let moves = [
            ("up", icons::MOVE_UP, at.checked_sub(1), "Already first."),
            (
                "down",
                icons::MOVE_DOWN,
                Some(at + 1).filter(|_| !last),
                "Already last.",
            ),
        ];
        let moves = moves.map(|(direction, icon, to, end)| {
            let id = format!("screen-settings-quick-{slot}-{direction}");
            let name = format!("Move key {} {direction}", at + 1);
            kit::IconButton::new(ElementId::Name(id.into()), icon, name)
                .blocked(to.is_none().then_some(end))
                .on_click(change(Box::new(move |chosen| {
                    if let Some(to) = to.filter(|to| at.max(*to) < chosen.len()) {
                        chosen.swap(at, to);
                    }
                })))
        });
        let row = kit::h_flex()
            .gap(S)
            .child(kit::secondary_text(format!("Key {}", at + 1)))
            .child(kit::body_text(boxes[slot].1.clone()).flex_1().min_w_0())
            .child(kit::h_flex().flex_none().gap(XS).children(moves));
        keys = keys.child(row);
    }
    let help = "Choose up to nine actions. Move an action up or down to change its key.";
    let more = more_line(chosen.len());
    let more = more.map(|more| {
        kit::help(format!(
            "{more} They stay in the file as they are, after these."
        ))
    });
    let none = boxes
        .is_empty()
        .then(|| kit::text(Type::Body, colors().muted, "No quick actions are in play."));
    let height = window.viewport_size().height - DIALOG_INSET * 2. - XXL * 5.;
    let list = |id: &'static str, rows| {
        let rows = kit::scroll_column(id, rows).fit();
        kit::v_flex().min_w_0().flex_1().max_h(height).child(rows)
    };
    let lists = kit::flex_row()
        .w_full()
        .items_start()
        .gap(L)
        .child(list("quick-choices", choices))
        .child(list("quick-order", keys));
    let column = kit::v_flex()
        .gap(XS)
        .child(kit::help(help))
        .children(more)
        .children(none);
    column.child(div().child(lists)).into_any_element()
}
