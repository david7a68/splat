//! The results of acts in a pane's footer (`design::Acts`) and a draft's save bar
//! (`design::Save`).
//!
//! ```ignore
//! let shown = root.app.timeline.acts.newest_first();
//! kit::Pane::form("timeline", &scope).messages(kit::acts(
//!     "timeline-acts", &scope, shown, cx, |root| &mut root.app.timeline, |book| &mut book.acts,
//! ))
//! ```
use super::{Button, IconButton, Message, OnClick, QuietSection, Status, Undo, UndoScope};
use crate::design::acts::{Act, Acts, undo};
use crate::design::{NO_CHANGES, Save, Tone};
use crate::gui::SplatRoot;
use crate::gui::icons;
use crate::gui::theme::{Density, S, XS, colors};
use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div,
};

/// The refusal of the last act if it did nothing, the newest result, then the older ones under
/// one closed section.
pub fn acts<'a, W: ?Sized + 'static>(
    id: &'static str,
    scope: &UndoScope,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
) -> Vec<AnyElement> {
    guarded(id, scope, acts, cx, world, store, |_| true)
}

/// `acts` whose Undo runs only while `allow` says so, for an Undo that can leave the campaign.
pub fn guarded<'a, W: ?Sized + 'static>(
    id: &'static str,
    scope: &UndoScope,
    acts: impl IntoIterator<Item = &'a Act<W>>,
    cx: &Context<SplatRoot>,
    world: fn(&mut SplatRoot) -> &mut W,
    store: fn(&mut W) -> &mut Acts<W>,
    allow: fn(&mut SplatRoot) -> bool,
) -> Vec<AnyElement> {
    let mut lines = acts.into_iter().map(|act| {
        let order = act.id;
        let named = |part: &str| SharedString::from(format!("{id}-{part}-{order:?}"));
        let refusal = Acts::is_refusal(act);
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
            message = message.action(Undo::new(scope, Some(order), button, press));
        }
        for (label, run) in act.offers.clone() {
            message = message.action(
                Button::quiet(named(&label), label)
                    .density(Density::Read)
                    .on_click(super::clicked(cx, move |root| run(world(root)))),
            );
        }
        let line = message
            .dismiss(
                IconButton::new(named("dismiss"), icons::CLOSE, "Dismiss this message").on_click(
                    super::clicked(cx, move |root| store(world(root)).dismiss(order)),
                ),
            )
            .into_any_element();
        (refusal, line)
    });
    let mut shown = Vec::new();
    // A refusal does not hide the result under it.
    for (refusal, line) in lines.by_ref() {
        shown.push(line);
        if !refusal {
            break;
        }
    }
    let older: Vec<_> = lines.map(|(_, line)| line).collect();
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

/// A draft's state word and Discard at the left, its Save at the right, and why Save waits
/// under them while the draft has changes. The parts' ids are `{id}-save` and `{id}-discard`.
#[derive(IntoElement)]
#[must_use = "place it with the fields it saves"]
pub struct SaveBar {
    id: &'static str,
    label: SharedString,
    word: Status,
    discard: Option<SharedString>,
    blocked: Option<SharedString>,
    key: bool,
    on_save: Option<OnClick>,
    on_discard: Option<OnClick>,
    on_cancel: Option<OnClick>,
}

impl SaveBar {
    pub fn new(id: &'static str, label: impl Into<SharedString>, save: &Save<'_>) -> Self {
        let (tone, word) = save.word();
        let (icon, color) = match tone {
            Tone::Info => (icons::OK, colors().muted),
            tone => tone.parts_in(colors().result),
        };
        Self {
            id,
            label: label.into(),
            word: Status::new(icon, word, color),
            discard: (save.changed && !save.conflict).then(|| "Discard".into()),
            blocked: save.blocked().map(|why| why.to_owned().into()),
            key: true,
            on_save: None,
            on_discard: None,
            on_cancel: None,
        }
    }

    /// Whether Ctrl+S is this form's: one form on screen at a time.
    pub fn key(mut self, owns: bool) -> Self {
        self.key = owns;
        self
    }

    pub fn on_save(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_save = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn on_discard(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_discard = Some(std::rc::Rc::new(handler));
        self
    }

    /// Close a form that has nothing to discard.
    pub fn on_cancel(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cancel = Some(std::rc::Rc::new(handler));
        self
    }
}

impl RenderOnce for SaveBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let part = |name: &str| SharedString::from(format!("{}-{name}", self.id));
        let ready = self.blocked.is_none();
        let mut save = Button::primary_when(ready, part("save"), self.label)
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
        super::v_flex()
            .child(
                super::h_flex()
                    .flex_wrap()
                    .gap(S)
                    .py(XS)
                    .child(super::status(&self.word))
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
