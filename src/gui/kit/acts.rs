use super::tooltip::tip;
use super::{Button, IconButton, Message, OnClick, QuietSection, Status};
use crate::design::acts::{Act, Acts, undo};
use crate::design::{NO_CHANGES, Save, SaveWord, Tone};
use crate::gui::SplatRoot;
use crate::gui::icons;
use crate::gui::theme::{Density, S, Type, TypeFace, XS};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

pub(crate) fn control(id: &str, part: &str, order: crate::design::ResultOrder) -> SharedString {
    format!("{id}-{part}-{order:?}").into()
}

/// The refusal of the last act if it did nothing, the newest result, then the older ones under
/// one closed section.
pub fn acts<'a, W: ?Sized + 'static>(
    id: &'static str,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
) -> Vec<AnyElement> {
    guarded(
        id,
        acts,
        cx,
        world,
        store,
        Guard {
            blocked: None,
            allow: |_| true,
        },
    )
}

pub struct Guard {
    pub blocked: Option<&'static str>,
    pub allow: fn(&mut SplatRoot) -> bool,
}

/// Show the current lock and check again at the press.
pub fn guarded<'a, W: ?Sized + 'static>(
    id: &'static str,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
    Guard { blocked, allow }: Guard,
) -> Vec<AnyElement> {
    let (mut shown, mut older, mut newest) = (Vec::new(), Vec::new(), true);
    for act in acts {
        let order = act.id;
        let named = |part: &str| control(id, part, order);
        let refusal = Acts::is_refusal(act);
        // A refusal does not hide the result under it.
        let first =
            refusal || act.refused.is_some() || (std::mem::take(&mut newest) && !act.dismissed);
        let (tone, words) = match &act.refused {
            _ if refusal => (Tone::Warning, act.words.clone()),
            Some(why) => (Tone::Warning, format!("{why} {}", act.words)),
            None if act.undo.is_some() => (Tone::Success, act.words.clone()),
            None => (Tone::Info, act.words.clone()),
        };
        let mut message = Message::new(tone, words);
        if let Some(label) = &act.undo {
            let button = Button::quiet(named("undo"), "Undo")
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
        for (label, run) in act.offers.clone() {
            message = message.action(
                Button::quiet(named(&label), label)
                    .density(Density::Read)
                    .on_click(super::clicked(cx, move |root| run(world(root)))),
            );
        }
        if first || act.undo.is_none() {
            let close = IconButton::new(named("dismiss"), icons::CLOSE, "Dismiss this message");
            message = message.dismiss(close.on_click(super::clicked(cx, move |root| {
                store(world(root)).dismiss(order);
            })));
        }
        let lines = if first { &mut shown } else { &mut older };
        lines.push(message.into_any_element());
    }
    if !older.is_empty() {
        let title = match older.len() {
            1 => "1 older result".to_owned(),
            count => format!("{count} older results"),
        };
        shown.push(
            QuietSection::new(SharedString::from(format!("{id}-older")), title)
                .children(older)
                .into_any_element(),
        );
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
    /// Give the reason the width of the whole header, with room for a way to the fault.
    pub fn reason_line(mut self, action: Option<Button>) -> (Self, gpui::Div) {
        let reason = self.reason.take().map(|words| {
            super::secondary_text(words.clone())
                .truncate()
                .id(SharedString::from(format!("{}-reason", self.id)))
                .tooltip(tip(words))
        });
        let line = super::h_flex()
            .min_h(Density::Read.control())
            .gap(S)
            .children(reason)
            .children(action);
        (self, line)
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
        let mut save = Button::primary_when(ready && self.key, part("save"), self.label)
            .key_when("Ctrl+S", self.key)
            .blocked(self.blocked.clone());
        if let Some(on_save) = self.on_save {
            save = save.on_click(move |event, window, cx| on_save(event, window, cx));
        }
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
                word.child(only.tooltip(tip(
                    "Splat keeps a local draft. Choose Save to update the file.".into(),
                )))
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
