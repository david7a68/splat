//! A party member made by hand, beside the list (state: `splat_party::members::ByHand`): its
//! heading, the save row (`design::save_row`), and its values: name, level and class, armor
//! class, hit points and initiative, the passives the party bar shows, and Guest. A new member's
//! form is the same, with Cancel while it is clean. A failed Save says why under the row and
//! keeps the values.
use crate::design::memo::Changed;
use crate::design::save_row::{Diagnosis, DraftOrigin, DraftState, Primary, SaveWeight};
use crate::gui::theme::{self, Density, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder, px,
};
use splat_party::members::{Draft, Field, Prompt, SAVE_OR_DISCARD};

/// Both Add controls send the next keystroke to Name. A refused switch leaves the old form alone.
pub(super) fn add(root: &mut SplatRoot) {
    super::inventory::close(root);
    let hand = &mut root.app.party.by_hand;
    hand.add();
    root.pages.party.focus_name = !hand.dirty();
}

fn form_key(draft: &Draft) -> String {
    draft
        .of
        .as_ref()
        .map_or_else(|| "new".to_owned(), |(id, ..)| id.to_string())
}

/// The fields and the form's discard result in the page footer share one Undo scope.
fn scope(key: &str) -> kit::UndoScope {
    kit::UndoScope::new(ElementId::Name(format!("party-hand:{key}").into()))
}

/// The pane, or `None` while no form is open.
pub(super) fn pane(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let c = colors();
    let draft = root.app.party.by_hand.form.clone()?;
    let key = form_key(&draft);
    let problem = draft.form.check_fields().err();
    let state = state(&draft, problem.as_ref().map(|(_, words)| words.as_str()));
    let focus_name = std::mem::take(&mut root.pages.party.focus_name) && draft.of.is_none();
    let title = draft
        .of
        .as_ref()
        .map_or("New character", |_| draft.saved.name.as_str());
    let picture = match &draft.of {
        Some((id, ..)) => {
            let path = root
                .app
                .party
                .by_hand
                .member(*id)
                .and_then(|m| m.portrait.as_deref());
            kit::portrait(path, title, px(splat_party::party::SHEET_PORTRAIT))
        }
        None => kit::h_flex()
            .size(px(splat_party::party::SHEET_PORTRAIT))
            .justify_center()
            .child(kit::icon(icons::PARTY, Type::Title, c.muted)),
    };
    let current = draft
        .of
        .as_ref()
        .and_then(|(id, ..)| root.app.party.manual_fight_hp(*id));
    let kind = current.map_or_else(
        || "Made by hand".to_owned(),
        |(hp, _)| format!("Made by hand · Current HP {hp}"),
    );
    let heading = kit::h_flex()
        .gap(M)
        .min_h(Density::Read.control())
        .child(picture)
        .child(
            kit::v_flex()
                .flex_1()
                .min_w_0()
                .child(kit::text::one_line(Type::Title, c.text, title.to_owned()))
                .child(kit::secondary_text(kind)),
        )
        // Marked as its list row is (`ByHand::unsaved`).
        .when(
            root.app.party.by_hand.unsaved() == Some(draft.of()),
            |line| line.child(kit::unsaved_mark("party-hand-unsaved")),
        )
        .when_some(draft.of.as_ref().map(|(id, ..)| *id), |line, id| {
            line.child(
                kit::Button::quiet("party-hand-delete", "Delete")
                    .name(format!("Delete {}", draft.saved.name))
                    .blocked(draft.dirty().then_some(SAVE_OR_DISCARD))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.party.by_hand.delete(id)
                    })),
            )
        });
    let save = match state.save_weight() {
        SaveWeight::Primary => kit::Button::primary("party-hand-save", "Save character"),
        SaveWeight::Secondary => kit::Button::secondary("party-hand-save", "Save character"),
    }
    .key_when("Ctrl+S", root.pages.save.on_page())
    .blocked(state.save_blocked().map(str::to_owned))
    .on_click(kit::clicked(cx, |root| {
        root.app.party.save_character();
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
    let explaining = draft.error.is_some() || !matches!(draft.prompt, Prompt::None | Prompt::Stay);
    let reason = if explaining {
        None
    } else if draft.of.is_none() && problem.is_some() {
        Some("Name, level, armor class and maximum HP are required.")
    } else if problem.is_some() || matches!(draft.prompt, Prompt::Stay) {
        None
    } else {
        state.row_reason()
    };
    let reason = div()
        .min_h(px(18.0))
        .children(reason.map(|words| kit::secondary_text(words.to_owned())));
    let row = row.child(div().flex_1()).child(save);
    let text = |field: Field, caption: &'static str, width: Option<gpui::Pixels>| {
        let mut input = kit::TextField::new(
            ElementId::Name(format!("party-hand-{caption}:{key}").into()),
            draft.form.value(field).to_owned(),
        )
        .name(caption)
        .focus(focus_name && field == Field::Name)
        // Two classes: the class and level show what the note holds and wait for it.
        .disabled(draft.locked.is_some() && matches!(field, Field::Level | Field::Class))
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.app.party.by_hand.edit(field, words);
        }));
        if let Some(width) = width {
            input = input.width(width);
        }
        let wrong = problem
            .as_ref()
            .filter(|(bad, _)| draft.dirty() && *bad == field && !explaining)
            .map(|(_, words)| words.clone().into());
        kit::field(caption, None, wrong, input)
    };
    let number = px(72.0);
    let line = || kit::flex_row().gap(M).items_start();
    let stat = |field, label| text(field, label, Some(number)).flex_1().min_w_0();
    let guest = draft.form.guest;
    let fields =
        kit::v_flex()
            .child(text(Field::Name, "Name", None))
            .child(
                line()
                    .child(text(Field::Level, "Level", Some(number)).flex_1().min_w_0())
                    .child(div().flex_1().min_w(px(160.0)).child(text(
                        Field::Class,
                        "Class",
                        None,
                    ))),
            )
            .children(draft.locked.clone().map(kit::help))
            .child(
                line()
                    .child(stat(Field::ArmorClass, "Armor class"))
                    .child(stat(Field::MaxHp, "Maximum HP"))
                    .child(stat(Field::Initiative, "Initiative modifier")),
            )
            .child(
                line()
                    .child(stat(Field::Perception, "Passive perception"))
                    .child(stat(Field::Insight, "Passive insight"))
                    .child(stat(Field::Investigation, "Passive investigation")),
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
        .child(kit::target(heading, "party-hand-heading"))
        .child(row)
        .child(reason);
    column = scope(&key).surface(column);
    if let Some(error) = &draft.error {
        column = column.child(kit::Message::new(kit::Tone::Error, error.clone()));
    }
    column = match &draft.prompt {
        Prompt::None => column,
        Prompt::Changed(words) if draft.error.as_ref() == Some(words) => column,
        Prompt::Stay if draft.error.is_some() => column,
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
                kit::v_flex().pt(S).child(fields),
            )))
            .size_full()
            .max_w(theme::READER_MEASURE)
            .into_any_element(),
    )
}

/// A press in the form's messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandAct {
    UndoDiscard,
}

/// `Draft discarded.` with `Undo discard`, in the Party footer, while its discarded
/// values stand (`ByHand::discarded`).
pub(super) fn discarded(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    use crate::design::outcome::{KeptOutcome, Messages, Notice, PaneFrame, UndoStep, Verb};
    if root.pages.party.review != super::Review::Closed {
        return Vec::new();
    }
    let Some(draft) = &root.app.party.by_hand.form else {
        return Vec::new();
    };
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
            Notice::new(crate::sentence!("Discarded the draft.")),
            UndoStep::of(Verb::Discard, name).pressed_as(HandAct::UndoDiscard),
        )
    }));
    kit::messages::lines(
        "party-hand-messages",
        &scope(&form_key(draft)),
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
fn state<'a>(draft: &Draft, problem: Option<&'a str>) -> DraftState<'a> {
    let new = draft.of.is_none();
    let mut state = DraftState::new(
        if new {
            DraftOrigin::New
        } else {
            DraftOrigin::Saved
        },
        Changed::from(draft.dirty()),
        Primary::Draft,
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
    let party = &mut root.app.party;
    let Some(draft) = &party.by_hand.form else {
        return;
    };
    let problem = draft.form.problem();
    if state(draft, problem.as_deref()).can_save() {
        party.save_character();
        cx.notify();
    }
}
