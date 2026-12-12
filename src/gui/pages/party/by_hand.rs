//! A party member made by hand, beside the list (state: `splat_party::members::ByHand`): its
//! heading, the save row (`design::save_row`), and its values: name, level and class, armor
//! class, hit points and initiative, the passives the party bar shows, and Guest. A new member's
//! form is the same, with Cancel while it is clean. A failed Save says why under the row and
//! keeps the values.
use crate::design::memo::Changed;
use crate::design::save_row::{Diagnosis, DraftOrigin, DraftState, Primary, SaveWeight};
use crate::gui::theme::{self, Density, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder, px,
};
use splat_party::members::{Draft, Field, Prompt, SAVE_OR_DISCARD};

/// The pane, or `None` while no form is open.
pub(super) fn pane(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let c = colors();
    let draft = root.app.party.by_hand.form.clone()?;
    let run_open = root.app.party_page.run_open;
    let key = draft
        .of
        .as_ref()
        .map_or_else(|| "new".to_owned(), |(id, ..)| id.to_string());
    let problem = draft.form.problem();
    let state = state(&draft, problem.as_deref(), run_open);
    let heading = kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::text(
            Type::Heading,
            c.text,
            match &draft.of {
                None => "New character".to_owned(),
                Some(_) => draft.saved.name.clone(),
            },
        ))
        .child(kit::text(Type::Small, c.muted, "Made by hand"))
        // Marked as its list row is (`ByHand::unsaved`).
        .when(
            root.app.party.by_hand.unsaved() == Some(draft.of()),
            |line| line.child(kit::unsaved_mark("party-hand-unsaved")),
        );
    let save = match state.save_weight() {
        SaveWeight::Primary => kit::Button::primary("party-hand-save", "Save character"),
        SaveWeight::Secondary => kit::Button::secondary("party-hand-save", "Save character"),
    }
    .key("Ctrl+S")
    .blocked(state.save_blocked().map(str::to_owned))
    .on_click(kit::clicked(cx, |root| {
        root.app.party.by_hand.save();
    }));
    let discard = cx.listener(|root: &mut SplatRoot, _, _, cx| {
        root.app.party.by_hand.discard();
        cx.notify();
    });
    let cancel = cx.listener(|root: &mut SplatRoot, _, _, cx| {
        root.app.party.by_hand.cancel();
        cx.notify();
    });
    let mut row = kit::h_flex().gap(S).min_h(Density::Scan.control()).child({
        let status = state.status();
        div().flex_none().whitespace_nowrap().child(kit::target(
            kit::status(&kit::Status::of(&status)).relative(),
            format!("Save row: {}", status.word),
        ))
    });
    if state.discard_shown() {
        row = row.child(kit::Button::quiet("party-hand-discard", "Discard").on_click(discard));
    } else if state.cancel_shown() {
        row = row.child(kit::Button::quiet("party-hand-cancel", "Cancel").on_click(cancel));
    }
    // The reason has a line of its own under the row, which keeps its room in every state, so
    // the first edit moves nothing and the pane's narrow width never squeezes the row.
    let reason = div().min_h(px(18.0)).children(
        state
            .row_reason()
            .map(|reason| kit::secondary_text(reason.to_owned())),
    );
    let row = row.child(div().flex_1()).child(save);
    let text = |field: Field, caption: &'static str, width: Option<gpui::Pixels>| {
        let mut input = kit::TextField::new(
            ElementId::Name(format!("party-hand-{caption}:{key}").into()),
            draft.form.value(field).to_owned(),
        )
        .name(caption)
        // Two classes: the class and level show what the note holds and wait for it.
        .disabled(draft.locked.is_some() && matches!(field, Field::Level | Field::Class))
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.app.party.by_hand.edit(field, words);
        }));
        if let Some(width) = width {
            input = input.width(width);
        }
        kit::field(caption, None, None, input)
    };
    let number = px(72.0);
    let line = || kit::flex_row().flex_wrap().gap(M);
    let guest = draft.form.guest;
    let fields =
        kit::v_flex()
            .child(text(Field::Name, "Name", None))
            .child(
                line()
                    .child(text(Field::Level, "Level", Some(number)))
                    .child(div().flex_1().min_w(px(160.0)).child(text(
                        Field::Class,
                        "Class",
                        None,
                    ))),
            )
            .children(draft.locked.clone().map(kit::help))
            .child(
                line()
                    .child(text(Field::ArmorClass, "Armor class", Some(number)))
                    .child(text(Field::MaxHp, "Hit points", Some(number)))
                    .child(text(Field::Initiative, "Initiative", Some(number))),
            )
            .child(
                line()
                    .child(text(Field::Perception, "Passive Perception", Some(number)))
                    .child(text(Field::Insight, "Passive Insight", Some(number)))
                    .child(text(
                        Field::Investigation,
                        "Passive Investigation",
                        Some(number),
                    )),
            )
            .child(
                kit::v_flex()
                    .gap(XS)
                    .child(
                        kit::Checkbox::new("party-hand-guest", "Guest", guest).on_click(
                            kit::clicked(cx, move |root| {
                                root.app.party.by_hand.set_guest(!guest);
                            }),
                        ),
                    )
                    .child(kit::help(
                        "A guest plays today but is not a member of the campaign.",
                    )),
            );
    let mut column = kit::v_flex()
        .gap(XS)
        .child(heading)
        .child(row)
        .child(reason);
    // The form is one Undo scope: its discard result and its fields.
    let scope = kit::UndoScope::new(ElementId::Name(format!("party-hand:{key}").into()));
    column = scope.surface(column);
    column = column.children(discarded(root, &draft, &scope, cx));
    if let Some(error) = &draft.error {
        column = column.child(kit::Message::new(kit::Tone::Error, error.clone()));
    }
    column = match &draft.prompt {
        Prompt::None => column,
        Prompt::Changed(words) if draft.error.as_ref() == Some(words) => column,
        Prompt::Stay => column.child(kit::Message::new(kit::Tone::Info, SAVE_OR_DISCARD)),
        Prompt::Changed(words) => {
            column.child(kit::Message::new(kit::Tone::Warning, words.clone()))
        }
        Prompt::ConfirmDiscard(words) => {
            let owner = draft.of();
            column.child(
                kit::Message::new(kit::Tone::Warning, words.clone())
                    .actions_under()
                    .action(
                        kit::Button::secondary("party-hand-keep", "Keep editing").on_click(
                            kit::clicked(cx, move |root| {
                                root.app.party.by_hand.answer_discard(owner, false);
                            }),
                        ),
                    )
                    .destructive(
                        kit::Button::destructive("party-hand-confirm", "Discard anyway").on_click(
                            kit::clicked(cx, move |root| {
                                root.app.party.by_hand.answer_discard(owner, true);
                            }),
                        ),
                    ),
            )
        }
    };
    Some(
        column
            .child(div().flex_1().min_h_0().child(kit::scroll_column(
                ElementId::Name(format!("party-hand-scroll:{key}").into()),
                kit::v_flex().pt(S).max_w(theme::LIST_MEASURE).child(fields),
            )))
            .size_full()
            .into_any_element(),
    )
}

/// A press in the form's messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandAct {
    UndoDiscard,
}

/// `Draft discarded.` with `Undo discard`, under the save row, while the open form's discarded
/// values stand (`ByHand::discarded`).
fn discarded(
    root: &SplatRoot,
    draft: &Draft,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    use crate::design::outcome::{KeptOutcome, Messages, Notice, PaneFrame, UndoStep, Verb};
    let Some(shown) = root.app.party.by_hand.discarded() else {
        return Vec::new();
    };
    let name = match draft.of {
        Some(_) => draft.saved.name.clone(),
        None => "new character".to_owned(),
    };
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    messages.kept(shown.outcome(&frame, |_| {
        KeptOutcome::Notice(
            Notice::new(crate::sentence!("Draft discarded.")),
            UndoStep::of(Verb::Discard, name).pressed_as(HandAct::UndoDiscard),
        )
    }));
    kit::messages::lines(
        "party-hand-messages",
        scope,
        messages.into_plain(),
        kit::messages::handler(cx, |root, press, _, cx| {
            if let (HandAct::UndoDiscard, Some(ticket)) = (press.id, press.ticket) {
                root.app.party.by_hand.undo_discard(ticket);
                cx.notify();
            }
        }),
    )
}

/// The form's save row, by the one rule of a save row.
fn state<'a>(draft: &Draft, problem: Option<&'a str>, run_open: bool) -> DraftState<'a> {
    let new = draft.of.is_none();
    let mut state = DraftState::new(
        if new {
            DraftOrigin::New
        } else {
            DraftOrigin::Saved
        },
        Changed::from(draft.dirty()),
        if run_open {
            Primary::Elsewhere
        } else {
            Primary::Draft
        },
    )
    .locks_campaign();
    if let Some(problem) = problem {
        state = state.check(if new {
            Diagnosis::incomplete(problem)
        } else {
            Diagnosis::refused(problem)
        });
    }
    if draft.error.is_some() {
        state = state.not_saved();
    }
    if new {
        state = state.cancels(None);
    }
    state
}

/// `Ctrl+S` on the Party page: the open form's Save, when it can.
pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    if root.pages.party.review != super::Review::Closed {
        return;
    }
    let party = &mut root.app.party.by_hand;
    let Some(draft) = &party.form else {
        return;
    };
    let problem = draft.form.problem();
    if state(draft, problem.as_deref(), root.app.party_page.run_open).can_save() {
        party.save();
        cx.notify();
    }
}
