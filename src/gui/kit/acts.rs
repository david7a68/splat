use super::WithTooltip as _;
use super::{Button, IconButton, Message, OnClick, Status, event_handler, properties};
use crate::design::acts::{Act, Acts, RedoPreview, refused_undo, undo};
use crate::design::{NO_CHANGES, Save, SaveWord, Tone};
use crate::gui::SplatRoot;
use crate::gui::icons;
use crate::gui::theme::{Density, S, Type, TypeFace, XS};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder,
};

pub(crate) fn control(id: &str, part: &str, order: crate::design::ResultOrder) -> SharedString {
    format!("{id}-{part}-{order:?}").into()
}

pub(crate) fn redo_copy(
    order: crate::design::ResultOrder,
    result: &str,
    text: std::sync::Arc<str>,
    preview: RedoPreview,
) -> Message {
    let mut words = format!("Redo failed · {result}");
    if let RedoPreview::Excerpt = preview {
        let start = crate::design::start_of(&text, 60);
        if !result.contains(&start) {
            words.push(' ');
            words.push_str(&start.replace('\n', " "));
        }
    }
    let name = format!("Copy text · {words}");
    Message::new(Tone::Warning, words).copy_with_name(
        control("redo", "copy", order),
        "Copy text",
        name,
        text,
    )
}

/// A refusal stays with its object. The window shows the newest completed action.
pub fn acts<'a, W: ?Sized + 'static>(
    id: &'static str,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
) -> Vec<AnyElement> {
    guarded(id, acts, cx, world, store, OPEN)
}

const OPEN: Guard = Guard {
    blocked: None,
    allow: |_| true,
};

pub struct Guard {
    pub blocked: Option<&'static str>,
    pub allow: fn(&mut SplatRoot) -> bool,
}

pub fn in_dialog<'a, W: ?Sized + 'static>(
    id: &'static str,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
) -> Vec<AnyElement> {
    lines(id, acts, cx, world, store, None)
}

/// Show the current lock and check again at the press.
pub fn guarded<'a, W: ?Sized + 'static>(
    id: &'static str,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
    guard: Guard,
) -> Vec<AnyElement> {
    lines(id, acts, cx, world, store, Some(guard))
}

fn lines<'a, W: ?Sized + 'static>(
    id: &'static str,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
    guard: Option<Guard>,
) -> Vec<AnyElement> {
    let dialog = guard.is_none();
    let Guard { blocked, allow } = guard.unwrap_or(OPEN);
    let mut shown = Vec::new();
    for act in acts {
        let order = act.id;
        let named = |part: &str| control(id, part, order);
        let refusal = Acts::is_refusal(act);
        let local = refusal || act.refused.is_some() || act.attention.is_some() || dialog;
        let build = || {
            let (tone, words) = match &act.refused {
                _ if refusal => (Tone::Warning, act.words.clone()),
                Some(why) => (Tone::Warning, refused_undo(why, &act.words)),
                None if act.undo.is_some() => (Tone::Success, act.words.clone()),
                None => (Tone::Info, act.words.clone()),
            };
            let mut message = Message::new(act.attention.unwrap_or(tone), words);
            if refusal || act.refused.is_some() {
                for (label, text) in &act.refusal_copies {
                    message = message.copy_named(named(label), label.clone(), text.clone());
                }
            }
            if let Some(label) = &act.undo {
                let button = Button::quiet(named("undo"), "Undo")
                    .mark(super::results::undo_target(order))
                    .name(label.clone())
                    .hint(label.clone())
                    .density(Density::Read);
                let press = super::on_act(cx, move |root| {
                    if allow(root) {
                        undo(world(root), store, order);
                    }
                });
                message = message.action(super::undo_button(button, press).blocked(blocked));
            }
            let offers = act.offers.iter().map(|offer| (offer, false));
            let removal = act.removal.iter().map(|offer| (offer, true));
            for ((label, run), removes) in offers.chain(removal) {
                let (id, run) = (named(label), run.clone());
                let button = match removes {
                    true => Button::destructive(id, label.clone()),
                    false => match &act.pair {
                        Some(pair) if pair.label() == *label => Button::pair(id, pair.clone()),
                        _ => Button::quiet(id, label.clone()),
                    },
                };
                let press = super::clicked(cx, move |root| {
                    if allow(root) {
                        run(world(root));
                    }
                });
                // An offer can name two creatures or a whole path. Keep the press inside the pane.
                message = message.action(button.fit().density(Density::Read).on_click(press));
            }
            if local || !act.dismissed {
                let close = IconButton::new(named("dismiss"), icons::CLOSE, "Dismiss this message");
                message = message.dismiss(close.on_click(super::clicked(cx, move |root| {
                    store(world(root)).dismiss(order);
                })));
            }
            message
        };
        if local {
            // The bar goes above a refusal and a question.
            let line = super::v_flex().relative().child(build());
            let line = line
                .child(super::results::keep_clear())
                .when(!dialog, |line| {
                    line.child(super::results::in_pane(cx, order))
                });
            shown.push(line.into_any_element());
        } else {
            super::results::report(cx, order, build, act.dismissed);
        }
    }
    shown
}

#[derive(IntoElement)]
#[must_use = "place it with the fields it saves"]
pub struct SaveBar {
    id: &'static str,
    label: SharedString,
    word: Status,
    unsaved: bool,
    local_draft: bool,
    steady: bool,
    discard: Option<SharedString>,
    blocked: Option<SharedString>,
    reason: Option<SharedString>,
    key: bool,
    on_save: Option<OnClick>,
    on_discard: Option<OnClick>,
    on_cancel: Option<OnClick>,
}

impl SaveBar {
    pub fn new(id: &'static str, label: impl Into<SharedString>, save: &Save<'_>) -> Self {
        let blocked: Option<SharedString> = save.blocked().map(|why| why.to_owned().into());
        Self {
            id,
            label: label.into(),
            word: Status::of(&save.status()),
            unsaved: save.word() == SaveWord::Unsaved,
            local_draft: false,
            steady: false,
            discard: (save.changed && !save.conflict).then(|| "Discard".into()),
            reason: blocked.clone().filter(|why| why != NO_CHANGES),
            blocked,
            key: true,
            on_save: None,
            on_discard: None,
            on_cancel: None,
        }
    }

    properties! {
        key(bool),
        /// `Draft only` under `Unsaved`: the file has none of these words yet.
        local_draft,
        /// The reason under the buttons has its line from the start, so that it moves no field.
        steady(bool),
    }
    /// A fixed header gives its reason a line. A short result can use the empty line.
    pub fn reason_line(mut self, action: Option<Button>) -> (Self, gpui::Div) {
        let reason = self
            .reason
            .take()
            .map(|words| super::secondary_text(words).truncate());
        let empty = reason.is_none() && action.is_none();
        let line = super::h_flex()
            .when(empty, |line| {
                line.relative().child(super::results::spare_line())
            })
            .min_h(Density::Read.control())
            .gap(S)
            .children(reason)
            .children(action);
        (self, line)
    }

    /// A new form as Splat made it: the DM can save it, and closing it loses nothing.
    pub fn untouched(mut self, untouched: bool) -> Self {
        if untouched {
            self.word = Status::of(&SaveWord::NoChanges.status());
            (self.unsaved, self.discard) = (false, None);
        }
        self
    }

    /// The words of Discard where another save bar can be on screen too.
    pub fn discard_words(mut self, words: &'static str) -> Self {
        self.discard = self.discard.map(|_| words.into());
        self
    }

    event_handler!(on_save(&gpui::ClickEvent));
    event_handler!(on_discard(&gpui::ClickEvent));
    event_handler!(on_cancel(&gpui::ClickEvent));
}

impl RenderOnce for SaveBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let part = |name: &str| SharedString::from(format!("{}-{name}", self.id));
        let ready = self.blocked.is_none();
        let save = Button::primary_when(ready && self.key, part("save"), self.label)
            .key_when("Ctrl+S", self.key)
            .blocked(self.blocked.clone());
        let save = save.when_some(self.on_save, |save, click| {
            save.on_click(move |event, window, cx| click(event, window, cx))
        });
        let discard = self
            .discard
            .zip(self.on_discard)
            .map(|(label, on_discard)| {
                Button::quiet(part("discard"), label)
                    .on_click(move |event, window, cx| on_discard(event, window, cx))
            });
        let cancel = self.on_cancel.filter(|_| discard.is_none()).map(|click| {
            Button::quiet(part("cancel"), "Cancel")
                .on_click(move |event, window, cx| click(event, window, cx))
        });
        let word = super::v_flex()
            .flex_none()
            .child(super::status(&self.word))
            // The first edit moves nothing.
            .when(self.local_draft, |word| {
                word.min_h(Type::Small.line_px() * 2.).justify_center()
            })
            .when(self.local_draft && self.unsaved, |word| {
                let only = super::secondary_text("Draft only").id(part("draft-only"));
                word.child(
                    only.with_tooltip("Splat keeps a local draft. Choose Save to update the file."),
                )
            });
        let why = self.reason.map(super::secondary_text);
        let room = self.steady.then(|| Type::Small.line_px());
        super::v_flex()
            .child(
                super::h_flex()
                    .flex_wrap()
                    .gap(S)
                    .py(XS)
                    .child(word)
                    .children(discard)
                    .children(cancel)
                    .child(div().flex_1())
                    .child(save),
            )
            .child(div().min_h(room.unwrap_or_default()).children(why))
    }
}
