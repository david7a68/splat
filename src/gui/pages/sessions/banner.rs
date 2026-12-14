//! The session banner (`Sessions::banner`): what cannot wait, on every page. The shell places it
//! below the page. The comparison, when visible, takes the note's warning and its choices.
//! Recording alerts and other notices stay here. At most a third of the window, then it scrolls.
use crate::design::outcome::plain::ChoiceForm as Kind;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::gpui_facade::{BannerAct, BannerChoice, BannerMessage};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*,
};
use splat_content_ui::note_editor::history::BodyRevision;
use std::time::{Duration, Instant};
use theme::{S, Type, XS};

const COPIED_FOR: Duration = Duration::from_secs(2);

/// Prepare once per frame. The note can draw in either pane, or neither.
pub(crate) fn prepare(root: &mut SplatRoot) {
    root.pages.sessions.banner = root.app.sessions.gv_banner(&root.app.processing);
}

pub(super) fn take_note_warning(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let Some(banner) = &mut root.pages.sessions.banner else {
        return Vec::new();
    };
    banner
        .messages
        .drain(std::mem::take(&mut banner.note))
        .enumerate()
        .map(|(at, warning)| message(at, warning, root.pages.sessions.copied_draft, cx))
        .collect()
}

/// The warnings left after the panes drew, below every page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let banner = root.pages.sessions.banner.take()?;
    let other = banner.other.map(|other| {
        kit::flex_row()
            .items_baseline()
            .gap(XS)
            .child(kit::icon(
                other.status.icon,
                Type::Small,
                theme::color(other.status.icon_color()),
            ))
            .child(kit::text(
                Type::Small,
                theme::color(other.status.word_color()),
                other.words,
            ))
            .child(kit::secondary_text(other.detail))
    });
    let messages = banner
        .messages
        .into_iter()
        .enumerate()
        .map(|(at, message)| self::message(at, message, root.pages.sessions.copied_draft, cx))
        .collect::<Vec<_>>();
    if other.is_none() && messages.is_empty() {
        return None;
    }
    let most = window.viewport_size().height / 3.0;
    Some(
        kit::status::page_notice()
            .max_h(most)
            .child(kit::scroll_column(
                "session-banner",
                kit::v_flex()
                    .gap(S)
                    .py(XS)
                    .children(other)
                    .children(messages),
            ))
            .into_any_element(),
    )
}

fn message(
    at: usize,
    message: BannerMessage,
    copied: Option<(BodyRevision, Instant)>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let BannerMessage {
        tone: words_tone,
        words,
        hover,
        choices,
    } = message;
    let mut shown = kit::Message::new(words_tone, words.clone());
    let mut dismiss = None;
    for choice in choices {
        let BannerChoice {
            words: label,
            kind,
            blocked,
            act,
        } = choice;
        if let BannerAct::AlertRetry {
            destination,
            settings_link,
            ..
        } = &act
        {
            if !destination.is_empty() {
                shown = shown.detail(kit::help(destination.clone()));
            }
            if let Some((words, slot)) = settings_link {
                let slot = *slot;
                shown = shown.after(
                    kit::Link::new(format!("retry-settings-{at}"), words.clone())
                        .small()
                        .wrap()
                        .on_click(kit::clicked(cx, move |root| {
                            root.app.sessions.gv_open_processing_settings(slot);
                        })),
                );
            } else if let Some(why) = &blocked {
                shown = shown.after(kit::help(why.clone()));
            }
        }
        let copy_icon = match &act {
            BannerAct::CopyDraft(revision) => {
                let just_copied = copied
                    .is_some_and(|(owner, at)| owner == *revision && at.elapsed() < COPIED_FOR);
                Some(if just_copied { icons::OK } else { icons::COPY })
            }
            _ => None,
        };
        let id = ElementId::Name(SharedString::from(format!("banner-{at}-{label}")));
        let click = cx.listener(move |root, _, _, cx| {
            let app = &mut root.app;
            if let Some(note) =
                app.sessions
                    .gv_banner_act(act.clone(), &root.ctx, &app.processing, &app.timeline)
            {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(note.words.to_string()));
                root.pages.sessions.copied_draft = Some((note.revision, Instant::now()));
                root.ctx.request_repaint_after(COPIED_FOR);
            }
            cx.notify();
        });
        match kind {
            Kind::Dismiss => {
                dismiss = Some(kit::IconButton::new(id, icons::CLOSE, label).on_click(click));
            }
            Kind::Lose => {
                shown = shown.destructive(
                    kit::Button::destructive(id, label)
                        .density(theme::Density::Read)
                        .blocked(blocked)
                        .on_click(click),
                );
            }
            _ => {
                let button = kit::Button::primary_when(kind == Kind::Primary, id, label);
                shown = shown.action(
                    button
                        .when_some(copy_icon, |button, icon| button.icon(icon))
                        .density(theme::Density::Read)
                        .blocked(blocked)
                        .on_click(click),
                );
            }
        }
    }
    let words = div().flex_1().min_w_0().child(shown);
    let words = match hover {
        Some(hover) => div()
            .id(ElementId::Name(SharedString::from(format!(
                "banner-words-{at}"
            ))))
            .flex_1()
            .min_w_0()
            .child(words)
            .with_tooltip(hover)
            .into_any_element(),
        None => words.into_any_element(),
    };
    kit::flex_row()
        .items_start()
        .gap(S)
        .child(words)
        .children(dismiss)
        .into_any_element()
}

use kit::WithTooltip as _;
