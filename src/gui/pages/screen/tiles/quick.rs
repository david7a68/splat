//! The quick-action tile, `Quick actions`: the quick actions chosen in its settings
//! (`screen::QuickActions`, each by its `trackers::ActionRef`), in the settings' order, as
//! secondary buttons that wrap. Each chosen reference resolves by one function
//! (`QuickActions::resolve`) to one action, several, or none; only one action is a button. A
//! press and a digit give the trackers the reference itself (`Trackers::press_quick`), never a
//! place: an action that asks opens its amount field in the button's place, in this tile only
//! (`AskedIn::Tile`), with the action's name before it; any other is pressed as Trackers presses
//! it, and the write finds the action again by the reference. The result and its Undo are the
//! trackers' one kept result, in the shared footer while the newest act's reference is one of
//! this tile's (`super::trackers_footer`).
//!
//! The digits 1 to 9 press action N while the tile has the keyboard, and each button shows its
//! digit then; a digit typed in a field is the field's (`keys::key_down`), and while any amount
//! field is open no digit presses anything. A chosen action no longer in play keeps its place as
//! its name, muted, and its digit does nothing; one whose label now names two actions says so,
//! and presses neither. The file keeps both references. With none chosen:
//! `No quick actions chosen`.
//!
//! **Nine at most.** A tile holds nine actions, one for each digit key (`screen::Nine`), so a
//! frame builds nine buttons at most. A file that names more (an edit by hand, a sync) keeps the
//! rest as it has them: the tile shows the first nine and `3 more chosen in DM screen.json.`
//!
//! **Settings.** One checkbox for each quick action in play, in the trackers' order, then each
//! chosen one that does not name one action now. The tile's order is the order the DM ticks
//! them; each ticked box shows its key (`Key 1`). With nine ticked, every other box is blocked
//! (`A tile holds nine quick actions.`). The file's entries past the ninth are not boxes: the
//! form says how many, and Save writes them back after the nine, as they are.
//!
//! **Cost.** The chosen actions and the result's owner are worked out once for each change of
//! the trackers or of the DM screen file (`Kept`); a frame with no change reads them.
use super::super::tile::{Body, Room, View};
use crate::design::memo::{Memo, Revision};
use crate::gui::pages::trackers::measure;
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::resolved::Resolved;
use crate::screen::{Nine, QUICK_FULL, QuickActions, TabKey};
use crate::trackers::ActionRef;
use crate::trackers::view::{ActOn, QuickAction};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window, div};
use std::sync::Arc;

/// The words of a quick-action tile with no action chosen.
pub(crate) const NONE_CHOSEN: &str = "No quick actions chosen";

crate::view_state! {
    /// What the quick-action tile keeps from frame to frame: its chosen actions as they resolve,
    /// by the trackers' revision and the DM screen file's.
    #[derive(Default)]
    pub(crate) struct Kept {
        chosen: Memo<(Revision, Revision), Arc<Chosen>>,
    }
}

/// The chosen actions as they resolve, by revision.
impl super::super::ViewState for Memo<(Revision, Revision), Arc<Chosen>> {}

/// The tile's chosen actions as they resolve now, in its order, and whether the trackers' newest
/// act is one of them (then its result is in the shared footer).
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
/// them (at most nine), and the file's entries past the ninth, which the save writes back as
/// they are.
pub(crate) struct Draft {
    chosen: Nine,
    beyond: Vec<ActionRef>,
}

impl Draft {
    pub(in crate::gui::pages::screen) fn of(quick: &QuickActions) -> Self {
        Self {
            chosen: quick.held().clone(),
            beyond: quick.beyond().to_vec(),
        }
    }

    pub(in crate::gui::pages::screen) fn settings(&self) -> crate::screen::QuickActions {
        QuickActions::new(self.chosen.clone(), self.beyond.clone())
    }

    /// Tick or untick `action`: a ticked one goes last. A tenth is not taken (its box is
    /// blocked).
    fn toggle(&mut self, action: &ActionRef) {
        if !self.chosen.remove(action) {
            let _ = self.chosen.push(action.clone());
        }
    }
}

/// The line of the file's entries past the ninth: `3 more chosen in DM screen.json.`
fn more_line(more: usize) -> Option<String> {
    (more > 0).then(|| format!("{more} more chosen in DM screen.json."))
}

/// The chosen actions as they resolve, from the tile's kept work while the trackers and the file
/// did not change.
fn chosen(
    root: &mut SplatRoot,
    quick: &QuickActions,
    key: &TabKey,
    cx: &mut Context<SplatRoot>,
) -> Arc<Chosen> {
    let revisions = (root.app.trackers.revision(), root.app.screen.revision());
    let trackers = &root.app.trackers;
    root.pages
        .screen
        .tab(key, cx)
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
    // At most nine: the tile builds a button for each held action only.
    let slots: Vec<Slot> = quick
        .held()
        .as_slice()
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
    key: &TabKey,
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
    if quick.is_empty() {
        return View::body(Body::Empty {
            words: NONE_CHOSEN.into(),
            action: Some(
                super::super::settings::quick_button(root, &room.key, cx)
                    .line_start()
                    .into_any_element(),
            ),
        });
    }
    if let Some(fault) = super::trackers_fault(&root.app.trackers) {
        return View::body(Body::Missing {
            words: fault,
            next: None,
        });
    }
    let chosen = chosen(root, quick, &room.key, cx);
    let from = super::asked_in(&room.key);
    // Each button's press carries the owner the tile was drawn for (`trackers::view::Asker`).
    let asker = root.app.trackers.asker(from.clone());
    let tile_focus = root.pages.screen.tab(&room.key, cx).focus.clone();
    // The digits press while the tile holds the keyboard: then each button shows its own.
    let digits = tile_focus.contains_focused(window, cx);
    let name = room.key.element_name();
    let asking = root
        .app
        .trackers
        .asking(&from)
        .and_then(|asking| Some((asking.asked.amount()?.clone(), asking.typed.to_owned())));
    let mut buttons: Vec<AnyElement> = Vec::with_capacity(chosen.slots.len());
    // The chosen actions that name no one action: wrong references, under the title line's
    // warning mark (`View::warning`) and in their place, unpressable.
    let mut wrong: Vec<String> = Vec::new();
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
                    root,
                    &room.key,
                    cx,
                    move |root, words: &str, _, cx| {
                        root.app.trackers.set_typed(&typed_in, words);
                        cx.notify();
                    },
                ))
                .on_enter(super::super::tile::on_act(
                    root,
                    &room.key,
                    cx,
                    move |root, _, cx| {
                        root.app.trackers.end_asking(&entered, true);
                        cx.notify();
                    },
                ))
                .on_escape(super::super::tile::on_act(
                    root,
                    &room.key,
                    cx,
                    move |root, _, cx| {
                        root.app.trackers.end_asking(&escaped, false);
                        cx.notify();
                    },
                ))
                .on_blur(super::super::tile::on_act(
                    root,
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
                wrong.push(format!("More than one action is named “{words}”."));
                buttons.push(not_a_button(format!(
                    "{words} (more than one action has this name)"
                )));
                continue;
            }
            Resolved::None => {
                wrong.push(format!("“{words}” is not in play."));
                buttons.push(not_a_button(format!("{words} (not in play)")));
                continue;
            }
        }
        let digit = (n < 9).then(|| (n + 1).to_string());
        let hint = match &digit {
            Some(digit) => format!("{words} ({digit})"),
            None => words.clone(),
        };
        let (pressed, by) = (slot.reference.clone(), asker.clone());
        buttons.push(
            kit::Button::secondary(id, words)
                .key_before(digit, digits)
                .hint(hint)
                .density(Density::Read)
                .on_click(super::super::tile::on(
                    root,
                    &room.key,
                    cx,
                    move |root, _, _, cx| {
                        root.app.trackers.press_quick(&pressed, by.clone());
                        cx.notify();
                    },
                ))
                .into_any_element(),
        );
    }
    let more = more_line(quick.beyond().len())
        .map(|words| kit::text(Type::Small, colors().muted, words).into_any_element());
    let warning = match wrong.len() {
        0 => None,
        1 => wrong.pop(),
        n => Some(format!(
            "{} cannot be pressed.",
            crate::design::count(n, "chosen action", "chosen actions")
        )),
    };
    let view = View::body(Body::Content(
        div()
            .flex()
            .flex_col()
            .gap(S)
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(S)
                    .w_full()
                    .children(buttons),
            )
            .children(more)
            .into_any_element(),
    ));
    match warning {
        Some(words) => view.warning(words),
        None => view,
    }
}

/// A digit 1 to 9 presses chosen action N while the tile has the keyboard. One that is no button
/// now (not in play, or a label of two actions) does nothing, and so does every digit while an
/// amount field is open in any view.
pub(super) fn key(
    root: &mut SplatRoot,
    held: &TabKey,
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
        // A key acts on the page as it is at the key, as every key of the page does.
        let asker = root.app.trackers.asker(super::asked_in(held));
        root.app.trackers.press_quick(&slot.reference, asker);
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
    for chosen in draft.chosen.as_slice() {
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
        "The tile shows them in the order you tick them, nine at most. Keys 1 to 9 press them.",
    ));
    // The file's entries past the ninth: kept in the file as they are, after the ticked ones.
    if let Some(more) = more_line(draft.beyond.len()) {
        column = column.child(kit::help(format!(
            "{more} They stay in the file as they are, after these."
        )));
    }
    if boxes.is_empty() {
        column = column.child(kit::text(
            Type::Body,
            c.muted,
            "No quick actions are in play.",
        ));
    }
    for (slot, (reference, words)) in boxes.into_iter().enumerate() {
        let place = draft
            .chosen
            .as_slice()
            .iter()
            .position(|chosen| *chosen == reference);
        let toggled = reference.clone();
        let checkbox = kit::Checkbox::new(
            ElementId::Name(format!("screen-settings-quick-{slot}").into()),
            words,
            place.is_some(),
        )
        .blocked((place.is_none() && draft.chosen.is_full()).then_some(QUICK_FULL))
        .on_click(super::super::settings::on_draft(
            root,
            cx,
            move |draft, _| {
                if let super::super::settings::DraftMut::QuickActions(draft) = draft {
                    draft.toggle(&toggled);
                }
            },
        ));
        column = column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(S)
                .child(checkbox)
                .children(
                    place.map(|at| kit::text(Type::Small, c.muted, format!("Key {}", at + 1))),
                ),
        );
    }
    column.into_any_element()
}
