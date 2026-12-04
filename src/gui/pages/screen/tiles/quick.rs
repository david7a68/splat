//! The quick-action tile, `Quick actions`: the quick actions chosen in its settings
//! (`screen::QuickActions`, each by its `trackers::ActionRef`), in the settings' order, as
//! secondary buttons that wrap. Each chosen reference resolves by one function
//! (`QuickActions::resolve`) to one action, several, or none; only one action is a button. A
//! press and a digit give the trackers the reference itself (`Trackers::press_quick`), never a
//! place: an action that asks opens its amount field in the button's place, in this tile only
//! (`AskedIn::Tile`), with the action's name before it; any other is pressed as Trackers presses
//! it, and the write finds the action again by the reference. The result and its Undo are the
//! trackers' one kept result, in this tile's footer while the newest act's reference is one of
//! this tile's (`super::trackers_footer`).
//!
//! The digits 1 to 9 press action N while the tile has the keyboard, and each button shows its
//! digit then; a digit typed in a field is the field's (`keys::key_down`), and while any amount
//! field is open no digit presses anything. A chosen action no longer in play keeps its place as
//! its name, muted, and its digit does nothing; one whose label now names two actions says so,
//! and presses neither. The file keeps both references. With none chosen:
//! `No quick actions chosen`.
//!
//! **Settings.** One checkbox for each quick action in play, in the trackers' order, then each
//! chosen one that does not name one action now. The tile's order is the order the DM ticks
//! them; each ticked box shows its key (`Key 1`).
//!
//! **Cost.** The chosen actions and the result's owner are worked out once for each change of
//! the trackers or of the DM screen file (`Kept`); a frame with no change reads them.
use super::super::tile::{Body, Room, View};
use crate::design::memo::{Memo, Revision};
use crate::gui::pages::trackers::measure;
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::resolved::Resolved;
use crate::screen::{Kind, QuickActions, TileKey};
use crate::trackers::ActionRef;
use crate::trackers::view::{ActOn, AskedIn, QuickAction};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window, div};
use std::sync::Arc;

/// The words of a quick-action tile with no action chosen.
pub(crate) const NONE_CHOSEN: &str = "No quick actions chosen";

/// What the quick-action tile keeps from frame to frame: its chosen actions as they resolve, by
/// the trackers' revision and the DM screen file's.
#[derive(Default)]
pub(crate) struct Kept {
    chosen: Memo<(Revision, Revision), Arc<Chosen>>,
}

/// The tile's chosen actions as they resolve now, in its order, and whether the trackers' newest
/// act is one of them (then its result is in this tile's footer).
pub(crate) struct Chosen {
    slots: Vec<Slot>,
    owns_newest: bool,
}

/// One chosen action: its reference, what it names now, and its words (with what it does when
/// its label names two actions).
struct Slot {
    reference: ActionRef,
    resolved: Resolved<QuickAction>,
    words: String,
}

/// A quick-action tile's settings in progress: the chosen actions, in the order the DM ticked
/// them.
pub(crate) struct Draft {
    chosen: Vec<ActionRef>,
}

impl Draft {
    pub(super) fn of(quick: &QuickActions) -> Self {
        Self {
            chosen: quick.actions.clone(),
        }
    }

    pub(super) fn kind(&self) -> Kind {
        Kind::QuickActions(QuickActions {
            actions: self.chosen.clone(),
        })
    }

    /// Tick or untick `action`: a ticked one goes last.
    fn toggle(&mut self, action: &ActionRef) {
        match self.chosen.iter().position(|chosen| chosen == action) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(action.clone()),
        }
    }
}

/// The view a tile's amount field belongs to.
fn asked_in(key: &TileKey) -> AskedIn {
    AskedIn::Tile {
        grid: key.grid().0.clone(),
        tile: key.tile().0.clone(),
    }
}

/// The chosen actions as they resolve, from the tile's kept work while the trackers and the file
/// did not change.
fn chosen(
    root: &mut SplatRoot,
    quick: &QuickActions,
    key: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> Arc<Chosen> {
    let revisions = (root.app.trackers.revision(), root.app.screen.revision());
    let trackers = &root.app.trackers;
    root.pages
        .screen
        .tile(key, cx)
        .kind
        .quick
        .chosen
        .get_or(revisions, || Arc::new(work_out(trackers, quick)))
        .clone()
}

/// Resolve each chosen reference, and the newest act's owner, once.
fn work_out(trackers: &crate::trackers::Trackers, quick: &QuickActions) -> Chosen {
    #[cfg(test)]
    QUICK_WORK.with(|work| work.set(work.get() + 1));
    let actions = trackers.quick_actions();
    let slots: Vec<Slot> = quick
        .actions
        .iter()
        .map(|reference| Slot {
            reference: reference.clone(),
            resolved: owned(QuickActions::resolve(reference, &actions)),
            words: reference.words(same_label(&actions, reference).nth(1).is_some()),
        })
        .collect();
    // The newest act is this tile's when its reference is one of the tile's that names one
    // action; an act read from the ledger names its label only, so it is the tile's when that
    // label names one action.
    let newest = match trackers.newest_on() {
        Some(ActOn::Pressed(reference)) => Some(reference),
        Some(ActOn::Named {
            tracker,
            line,
            label,
        }) => {
            let named = ActionRef {
                tracker,
                line,
                label,
                does: Default::default(),
            };
            let mut matches = same_label(&actions, &named);
            match (matches.next(), matches.next()) {
                (Some(one), None) => Some(one.reference.clone()),
                _ => None,
            }
        }
        Some(ActOn::Notice) | None => None,
    };
    let owns_newest = newest.is_some_and(|newest| {
        slots
            .iter()
            .any(|slot| slot.reference == newest && slot.resolved.one().is_some())
    });
    Chosen { slots, owns_newest }
}

/// The actions of `reference`'s tracker and line with its label, whatever they do.
fn same_label<'a>(
    actions: &'a [QuickAction],
    reference: &'a ActionRef,
) -> impl Iterator<Item = &'a QuickAction> + 'a {
    actions.iter().filter(move |action| {
        action.reference.tracker == reference.tracker
            && action.reference.line == reference.line
            && action.reference.label == reference.label
    })
}

fn owned(resolved: Resolved<&QuickAction>) -> Resolved<QuickAction> {
    match resolved {
        Resolved::One(action) => Resolved::One(action.clone()),
        Resolved::Many(actions) => Resolved::Many(actions.into_iter().cloned().collect()),
        Resolved::None => Resolved::None,
    }
}

#[cfg(test)]
thread_local! {
    /// How many times this thread resolved a quick-action tile's actions: a frame with no change
    /// resolves none.
    pub(crate) static QUICK_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether the trackers' newest act is one of this tile's actions.
pub(super) fn owns_newest(
    root: &mut SplatRoot,
    quick: &QuickActions,
    key: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> bool {
    chosen(root, quick, key, cx).owns_newest
}

/// A chosen action that is no button now, by name, muted: no longer in play, or a label that
/// names two actions.
fn not_a_button(words: String) -> AnyElement {
    div()
        .min_h(Density::Read.control())
        .flex()
        .items_center()
        .child(kit::text(Type::Body, colors().muted, words))
        .into_any_element()
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    quick: &QuickActions,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if quick.actions.is_empty() {
        return View::body(Body::Empty {
            words: NONE_CHOSEN.into(),
            action: None,
        });
    }
    if let Some(fault) = super::trackers_fault(&root.app.trackers) {
        return View::body(Body::Missing {
            words: fault,
            next: None,
        });
    }
    let chosen = chosen(root, quick, &room.key, cx);
    let from = asked_in(&room.key);
    let tile_focus = root.pages.screen.tile(&room.key, cx).focus.clone();
    // The digits press while the tile holds the keyboard: then each button shows its own.
    let digits = tile_focus.contains_focused(window, cx);
    let name = format!("{}-{}", room.key.grid().0, room.key.tile().0);
    let asking = root
        .app
        .trackers
        .asking(&from)
        .map(|asking| (asking.action.clone(), asking.typed.to_owned()));
    let mut buttons: Vec<AnyElement> = Vec::with_capacity(chosen.slots.len());
    for (n, slot) in chosen.slots.iter().enumerate() {
        let words = slot.words.clone();
        let id = ElementId::Name(format!("screen-quick-{name}-{n}").into());
        // The amount field of this slot's reference stays in its place, also when the
        // reference named no action at its Enter: its number stays in view with the reason in
        // the footer.
        if let Some((_, typed)) = asking
            .as_ref()
            .filter(|(asked, _)| *asked == slot.reference)
        {
            let focus = root.app.trackers.take_focus_asking(&from);
            let (typed_in, entered, escaped, blurred) =
                (from.clone(), from.clone(), from.clone(), from.clone());
            let field = kit::TextField::new(id, typed.clone())
                .placeholder(crate::gui::pages::trackers::AMOUNT)
                .name(words.clone())
                .tight()
                .width(measure::amount_width(window))
                .focus(focus)
                .on_change(super::super::tile::on(
                    &room.key,
                    cx,
                    move |root, words: &str, _, cx| {
                        root.app.trackers.set_typed(&typed_in, words);
                        cx.notify();
                    },
                ))
                .on_enter(super::super::tile::on_act(
                    &room.key,
                    cx,
                    move |root, _, cx| {
                        root.app.trackers.end_asking(&entered, true);
                        cx.notify();
                    },
                ))
                .on_escape(super::super::tile::on_act(
                    &room.key,
                    cx,
                    move |root, _, cx| {
                        root.app.trackers.end_asking(&escaped, false);
                        cx.notify();
                    },
                ))
                .on_blur(super::super::tile::on_act(
                    &room.key,
                    cx,
                    move |root, _, cx| {
                        root.app.trackers.end_asking(&blurred, false);
                        cx.notify();
                    },
                ));
            buttons.push(crate::gui::pages::trackers::amount_in_place(&words, field));
            continue;
        }
        match &slot.resolved {
            Resolved::One(_) => {}
            Resolved::Many(_) => {
                buttons.push(not_a_button(format!(
                    "{words} (more than one action has this name)"
                )));
                continue;
            }
            Resolved::None => {
                buttons.push(not_a_button(format!("{words} (not in play)")));
                continue;
            }
        }
        let digit = (n < 9).then(|| (n + 1).to_string());
        let hint = match &digit {
            Some(digit) => format!("{words} ({digit})"),
            None => words.clone(),
        };
        let (pressed, from) = (slot.reference.clone(), from.clone());
        buttons.push(
            kit::Button::secondary(id, words)
                .key_before(digit, digits)
                .hint(hint)
                .density(Density::Read)
                .on_click(super::super::tile::on(
                    &room.key,
                    cx,
                    move |root, _, _, cx| {
                        root.app.trackers.press_quick(&pressed, from.clone());
                        cx.notify();
                    },
                ))
                .into_any_element(),
        );
    }
    View::body(Body::Content(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(S)
            .w_full()
            .children(buttons)
            .into_any_element(),
    ))
}

/// A digit 1 to 9 presses chosen action N while the tile has the keyboard. One that is no button
/// now (not in play, or a label of two actions) does nothing, and so does every digit while an
/// amount field is open in any view.
pub(super) fn key(
    root: &mut SplatRoot,
    held: &TileKey,
    quick: &QuickActions,
    key: &str,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some(n) = key.parse::<usize>().ok().filter(|n| (1..=9).contains(n)) else {
        return false;
    };
    if root.app.trackers.asking_open() {
        return true;
    }
    let chosen = chosen(root, quick, held, cx);
    if let Some(slot) = chosen
        .slots
        .get(n - 1)
        .filter(|slot| slot.resolved.one().is_some())
    {
        root.app
            .trackers
            .press_quick(&slot.reference, asked_in(held));
    }
    true
}

/// The settings form: one checkbox for each quick action, in the trackers' order, then each
/// chosen action that names no one action now; a ticked box shows its key.
pub(super) fn form(root: &SplatRoot, draft: &Draft, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    // The trackers keep their list of actions, with each one's mark, for each revision
    // (`Trackers::quick_actions`); the chosen ones the DM ticked by hand are a small list.
    let actions = root.app.trackers.quick_actions();
    let mut boxes: Vec<(ActionRef, String)> = actions
        .iter()
        .map(|action| {
            (
                action.reference.clone(),
                format!(
                    "{} · {}",
                    action.reference.words(action.marked),
                    action.tracker
                ),
            )
        })
        .collect();
    for chosen in &draft.chosen {
        match QuickActions::resolve(chosen, &actions) {
            Resolved::One(_) => {}
            Resolved::Many(_) => boxes.push((
                chosen.clone(),
                format!(
                    "{} (more than one action has this name)",
                    chosen.words(true)
                ),
            )),
            Resolved::None => {
                boxes.push((
                    chosen.clone(),
                    format!("{} (not in play)", chosen.words(false)),
                ));
            }
        }
    }
    let mut column = div().flex().flex_col().gap(XS).child(kit::help(
        "The tile shows them in the order you tick them. Keys 1 to 9 press the first nine.",
    ));
    if boxes.is_empty() {
        column = column.child(kit::text(
            Type::Body,
            c.muted,
            "No quick actions are in play.",
        ));
    }
    for (slot, (reference, words)) in boxes.into_iter().enumerate() {
        let place = draft.chosen.iter().position(|chosen| *chosen == reference);
        let toggled = reference.clone();
        let checkbox = kit::Checkbox::new(
            ElementId::Name(format!("screen-settings-quick-{slot}").into()),
            words,
            place.is_some(),
        )
        .on_click(super::super::settings::on_draft(cx, move |draft, _| {
            if let super::Draft::QuickActions(draft) = draft {
                draft.toggle(&toggled);
            }
        }));
        column = column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(S)
                .child(checkbox)
                .children(
                    place
                        .filter(|at| *at < 9)
                        .map(|at| kit::text(Type::Small, c.muted, format!("Key {}", at + 1))),
                ),
        );
    }
    column.into_any_element()
}
