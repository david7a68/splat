//! The tracker actions that the DM chose, as buttons with a digit key each.
use super::super::settings::{self, Value};
use super::super::tile::{self, Body, Room, View};
use crate::gui::pages::trackers::{self, measure};
use crate::gui::theme::{DIALOG_INSET, Density, L, S, Type, XS, XXL, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Kind, QUICK_FULL, QUICK_MOST, TabKey};
use crate::trackers::view::{Asked, Asking, QuickAction};
use crate::trackers::{ActionRef, Trackers};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
};

const NONE_CHOSEN: &str = "No quick actions chosen";

const IN_FILE: &str = "The file has this action after the ninth.";

fn more_line(more: usize) -> Option<String> {
    let verb = if more == 1 { "is" } else { "are" };
    (more > 0).then(|| format!("This tile shows nine. {more} more {verb} chosen."))
}

/// A sync took the action out of the tile while its amount was open there.
pub(in crate::gui::pages::screen) fn lost_amount(
    trackers: &Trackers,
    key: &TabKey,
    kind: Option<&Kind>,
) -> bool {
    let asking = trackers.asking(&super::asked_in(key));
    asking.is_some_and(|ask| match (&ask.asked, kind) {
        (Asked::Amount(of), Some(Kind::QuickActions(chosen))) => {
            !chosen.iter().take(QUICK_MOST).any(|chosen| chosen == of)
        }
        (Asked::Amount(_), Some(Kind::Trackers)) => {
            let mut actions = trackers.quick_actions.iter();
            !actions.any(|action| ask.asked.at_button(&action.reference))
        }
        _ => true,
    })
}

fn resolve<'a>(root: &'a SplatRoot, chosen: &ActionRef) -> Option<&'a QuickAction> {
    let mut actions = root.app.trackers.quick_actions.iter();
    actions.find(|action| action.reference == *chosen)
}

fn chosen_words(
    trackers: &Trackers,
    shown: &[ActionRef],
    chosen: &ActionRef,
    asks: bool,
) -> String {
    let words = chosen.button_words(asks);
    let twin = |other: &ActionRef| other.tracker != chosen.tracker && other.label == chosen.label;
    if shown.iter().any(twin)
        && let Some(name) = trackers.tracker_name(&chosen.tracker)
    {
        return format!("{name} · {words}");
    }
    words
}

pub(super) fn view(room: &mut Room, chosen: &[ActionRef]) -> View {
    if chosen.is_empty() {
        let choose = settings::quick_button(&room.key, room.cx).into_any_element();
        return View::empty(NONE_CHOSEN, (!room.arranging).then_some(choose));
    }
    if let Some(fault) = super::trackers_fault(room.root) {
        return fault;
    }
    let shown = &chosen[..chosen.len().min(QUICK_MOST)];
    let from = super::asked_in(&room.key);
    let focus = !room.arranging && room.root.app.trackers.take_focus_asking(&from);
    let holds = room
        .state()
        .focus
        .clone()
        .contains_focused(room.window, room.cx);
    let room = &*room;
    let root = &*room.root;
    let trackers = &root.app.trackers;
    let asking = trackers.asking(&from);
    let slots = shown.iter().map(|chosen| {
        let asked = asking.filter(|ask| matches!(&ask.asked, Asked::Amount(of) if of == chosen));
        let action = resolve(root, chosen);
        let asks = asked.is_some() || action.is_some_and(|a| a.asks);
        let words = chosen_words(trackers, shown, chosen, asks);
        (chosen, action, asked, words)
    });
    if room.arranging {
        let labels =
            slots.map(|(_, _, _, words)| kit::text::one_line(Type::Body, colors().text, words));
        let labels = kit::wrapping_row().gap(S).w_full().children(labels);
        return View::body(Body::Content(labels.into_any_element()));
    }
    let paused = trackers.asking.is_some();
    let show_keys = holds && !paused;
    let mut wrong = Vec::new();
    let mut buttons: Vec<AnyElement> = Vec::new();
    for (n, (chosen, action, asked, words)) in slots.enumerate() {
        if let Some(ask) = asked {
            buttons.push(amount(room, chosen, ask, &words, focus));
            continue;
        }
        let Some(action) = action else {
            wrong.push(format!("“{words}” is not in play."));
            let words = format!("{words} (not in play)");
            let words = kit::text(Type::Body, colors().muted, words);
            let key = (n + 1).to_string();
            let slot = div()
                .flex_none()
                .w(kit::measure::width(room.window, Type::Small, &key))
                .children(show_keys.then(|| kit::secondary_text(key)));
            let line = kit::h_flex()
                .max_w(room.content_width())
                .min_h(Density::Read.control())
                .gap(XS)
                .child(words.min_w_0())
                .child(slot);
            buttons.push(line.into_any_element());
            continue;
        };
        let (button, width) = press(room, action, words, Some((n + 1, show_keys)));
        let mark =
            super::super::tracker_target(root, crate::trackers::Target::Quick(chosen.clone()));
        buttons.push(trackers::quick_button(button.mark(mark), width));
    }
    let more = more_line(chosen.len() - shown.len()).map(|words| {
        let row = kit::wrapping_row().gap(S).child(kit::secondary_text(words));
        row.child(settings::quick_button(&room.key, room.cx))
    });
    let buttons = kit::wrapping_row()
        .items_start()
        .gap(S)
        .w_full()
        .children(buttons);
    let paused = paused.then(|| kit::secondary_text("Number keys paused"));
    let column = kit::v_flex().gap(S).w_full().child(buttons);
    let column = column.children(paused).children(more);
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

/// The field of an action that asks, in its button's place. The tile takes the keyboard back when
/// it closes, so the next digit presses the next button.
pub(super) fn amount(
    room: &Room,
    chosen: &ActionRef,
    ask: &Asking,
    words: &str,
    focus: bool,
) -> AnyElement {
    let window = &*room.window;
    let from = super::asked_in(&room.key);
    let end = |keep: bool| {
        let (from, tile) = (from.clone(), room.key.tile.clone());
        tile::on_act(&room.key, room.cx, move |root, window, cx| {
            root.app.trackers.end_asking(&from, keep);
            if root.app.trackers.asking(&from).is_none() {
                super::super::tabs::focus(root, &tile, window, cx);
            }
        })
    };
    let (typed, blurred) = (from.clone(), from.clone());
    let field = kit::TextField::new(room.id(&id_part(chosen)), ask.typed.to_owned())
        .focus(focus)
        .on_change(room.on(move |root, words: &str, _, _| {
            root.app.trackers.set_typed(&typed, words);
        }))
        .on_enter(end(true))
        .on_escape(end(false))
        .on_blur(tile::on_act(&room.key, room.cx, move |root, window, _| {
            if window.is_window_active() {
                root.app.trackers.blur_asking(&blurred);
            }
        }));
    let width = measure::amount_slot(window, words).min(room.content_width());
    let label = words.strip_suffix('…').unwrap_or(words);
    trackers::amount_in_place(window, label, field, width, ask, focus)
}

pub(super) fn words(action: &QuickAction, asks: bool) -> String {
    let label = &action.reference.label;
    label.clone() + if asks { "…" } else { "" }
}

fn plain(room: &Room, action: &QuickAction, words: String) -> kit::Button {
    kit::Button::secondary(room.id(&id_part(&action.reference)), words)
        .suffix(action.suffix.clone())
        .density(Density::Read)
}

/// The room that an action takes in a line.
pub(super) fn width(room: &Room, action: &QuickAction, asks: bool, compact: bool) -> Pixels {
    let words = words(action, asks);
    match asks {
        true => measure::amount_slot(room.window, &words),
        false if compact => plain(room, action, words).compact().width(room.window),
        false => plain(room, action, words).width(room.window),
    }
}

/// The button of an action and the width to reserve for its amount field, if any.
pub(super) fn press(
    room: &Room,
    action: &QuickAction,
    words: String,
    digit: Option<(usize, bool)>,
) -> (kit::Button, Option<Pixels>) {
    let window = &*room.window;
    let reserved = action.asks.then(|| measure::amount_slot(window, &words));
    let hint = match digit {
        Some((n, _)) => format!("{words} ({n}) · {}", action.effects),
        None => format!("{words} · {}", action.effects),
    };
    let button = plain(room, action, words).name(action.button_name());
    let button = digit.into_iter().fold(button, |button, (n, shown)| {
        button.key_slot(n.to_string(), shown)
    });
    let button = match room.content_width() < button.width(window) {
        true => button.compact(),
        false => button,
    };
    let (pressed, by) = (action.reference.clone(), super::asked_in(&room.key));
    let press = room.on(move |root, _, _, _| root.app.trackers.press_quick(&pressed, &by));
    (button.hint(hint).on_click(press), reserved)
}

pub(super) fn key(root: &mut SplatRoot, held: &TabKey, chosen: &[ActionRef], key: &str) -> bool {
    let Some(n) = key.parse().ok().filter(|n| (1..=QUICK_MOST).contains(n)) else {
        return false;
    };
    let chosen = chosen
        .get(n - 1)
        .filter(|chosen| resolve(root, chosen).is_some());
    if let Some(chosen) = chosen.filter(|_| root.app.trackers.asking.is_none()) {
        root.app
            .trackers
            .press_quick(chosen, &super::asked_in(held));
    }
    true
}

/// A live amount field keeps its place through an effect change.
pub(super) fn id_part(action: &ActionRef) -> String {
    let line = action.line.as_deref().unwrap_or_default();
    format!("quick-{}-{line}-{}", action.tracker, action.label)
}

/// The form can show both effects at once. Each control follows its saved action.
fn setting_id(action: &ActionRef, part: &str) -> ElementId {
    ElementId::Name(format!("screen-settings-{part}-{action:?}").into())
}

fn change(
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut Vec<ActionRef>) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    settings::on_draft(cx, move |value, _: &gpui::ClickEvent| {
        if let Value::Quick(chosen) = value {
            act(chosen);
        }
    })
}

pub(crate) fn form(
    root: &SplatRoot,
    (chosen, rest): (&[ActionRef], &[ActionRef]),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let boxes = root.app.trackers.quick_actions.iter().map(|action| {
        let words = action.reference.button_words(action.asks);
        let words = format!("{words} · {}", action.tracker);
        let choice = match action.effects.strip_prefix(&action.tracker) {
            Some(effect) if effect.starts_with(' ') => format!("{words}{effect}"),
            _ => format!("{words} · {}", action.effects),
        };
        (action.reference.clone(), words, choice)
    });
    let gone = chosen
        .iter()
        .filter(|chosen| resolve(root, chosen).is_none());
    let gone = gone.map(|gone| {
        let words = chosen_words(&root.app.trackers, chosen, gone, false);
        let words = format!("{words} (not in play)");
        (gone.clone(), words.clone(), words)
    });
    let boxes: Vec<_> = boxes.chain(gone).collect();
    let list = || kit::v_flex().gap(XS);
    let mut choices = list().child(kit::group_heading("Actions", 0, false));
    let mut keys = list().child(kit::group_heading("Key order", 0, false));
    for (action, _, label) in &boxes {
        let at = chosen.iter().position(|chosen| chosen == action);
        let toggled = action.clone();
        let toggle = change(cx, move |chosen| {
            match chosen.iter().position(|chosen| *chosen == toggled) {
                Some(at) => drop(chosen.remove(at)),
                None => chosen.push(toggled.clone()),
            }
        });
        let waits = match at {
            Some(_) => None,
            None if rest.contains(action) => Some(IN_FILE),
            None => (chosen.len() >= QUICK_MOST).then_some(QUICK_FULL),
        };
        let id = setting_id(action, "choose");
        let choice = kit::Checkbox::new(id, label.clone(), at.is_some())
            .blocked(waits)
            .on_click(toggle);
        choices = choices.child(choice);
    }
    for (at, action) in chosen.iter().enumerate() {
        let Some((_, words, _)) = boxes.iter().find(|(other, ..)| other == action) else {
            continue;
        };
        let last = at + 1 == chosen.len();
        let moves = [
            ("up", icons::MOVE_UP, at.checked_sub(1), "Already first."),
            (
                "down",
                icons::MOVE_DOWN,
                (!last).then_some(at + 1),
                "Already last.",
            ),
        ];
        let moves = moves.map(|(direction, icon, to, end)| {
            let id = setting_id(action, direction);
            let name = format!("Move key {} {direction}", at + 1);
            kit::IconButton::new(id, icon, name)
                .blocked(to.is_none().then_some(end))
                .on_click(change(cx, move |chosen| {
                    if let Some(to) = to.filter(|to| at.max(*to) < chosen.len()) {
                        chosen.swap(at, to);
                    }
                }))
        });
        let row = kit::h_flex()
            .gap(S)
            .child(kit::secondary_text(format!("Key {}", at + 1)))
            .child(kit::body_text(words.clone()).flex_1().min_w_0())
            .child(kit::h_flex().flex_none().gap(XS).children(moves));
        keys = keys.child(row);
    }
    let help = "Choose up to nine actions. Move an action up or down to change its key.";
    let more = more_line(rest.len());
    let more = more.map(|more| {
        kit::help(format!(
            "{more} They stay in the file as they are, after these."
        ))
    });
    let none = boxes
        .is_empty()
        .then(|| kit::text(Type::Body, colors().muted, "No quick actions are in play."));
    let height = window.viewport_size().height - DIALOG_INSET * 2.;
    let height = height - XXL * if rest.is_empty() { 5. } else { 6. };
    let list = |id: &'static str, rows| {
        let rows = kit::scroll_column(id, rows).fit();
        kit::v_flex().min_w_0().flex_1().max_h(height).child(rows)
    };
    let lists = [list("quick-choices", choices), list("quick-order", keys)];
    let lists = kit::flex_row()
        .w_full()
        .items_start()
        .gap(L)
        .children(lists);
    let column = kit::v_flex().gap(XS).child(kit::help(help)).children(more);
    column
        .children(none)
        .child(div().child(lists))
        .into_any_element()
}
