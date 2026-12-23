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
        let named = |part: &str| SharedString::from(format!("{id}-{part}-{order:?}"));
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
            let (verb, label) = if !act.applied() {
                ("Redo", label.replacen("Undo", "Redo", 1))
            } else {
                ("Undo", label.clone())
            };
            let button = Button::quiet(named("undo"), verb)
                .name(label.clone())
                .hint(label)
                .density(Density::Read);
            let press = super::on_act(cx, move |root| {
                if allow(root) {
                    undo(world(root), store, order);
                }
            });
            let button = super::undo_button(button, press)
                .when(!act.applied(), |button| button.icon(icons::REDO));
            message = message.action(button.blocked(blocked));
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
    discard: Option<SharedString>,
    blocked: Option<SharedString>,
    key: bool,
    on_save: Option<OnClick>,
    on_discard: Option<OnClick>,
    on_cancel: Option<OnClick>,
}

impl SaveBar {
    pub fn new(id: &'static str, label: impl Into<SharedString>, save: &Save<'_>) -> Self {
        Self {
            id,
            label: label.into(),
            word: Status::of(&save.status()),
            unsaved: save.word() == SaveWord::Unsaved,
            local_draft: false,
            discard: (save.changed && !save.conflict).then(|| "Discard".into()),
            blocked: save.blocked().map(|why| why.to_owned().into()),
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
                word.min_h(Type::Small.line_px() * 2.)
            })
            .when(self.local_draft && self.unsaved, |word| {
                let only = super::secondary_text("Draft only").id(part("draft-only"));
                word.child(only.tooltip(tip(
                    "Splat keeps a local draft. Choose Save to update the file.".into(),
                )))
            });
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
            .children(
                self.blocked
                    .filter(|why| why != NO_CHANGES)
                    .map(super::secondary_text),
            )
    }
}
