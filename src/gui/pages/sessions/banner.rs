//! The session banner (`Sessions::banner`): what cannot wait, on every page. The shell places it
//! below the page. Note decisions stay here while the DM compares changes.
//! Recording alerts and other notices stay here. At most a third of the window, then it scrolls.
use crate::design::outcome::plain::ChoiceForm as Kind;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::gpui_facade::{BannerAct, BannerChoice, BannerMessage};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div,
};
use splat_content_ui::note_editor::history::BodyRevision;
use theme::{S, XS};

/// Prepare once per frame. The note can draw in either pane, or neither.
pub(crate) fn prepare(root: &mut SplatRoot) {
    root.pages.sessions.banner = root.app.sessions.gv_banner(&root.app.processing);
}

/// The warnings below every page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let banner = root.pages.sessions.banner.take()?;
    let copied = root
        .pages
        .sessions
        .copied_draft
        .as_ref()
        .and_then(kit::Copied::owner)
        .copied();
    let panel = root.app.sessions.notes_open
        && root.app.page != crate::Page::Sessions
        && root.app.lookup.place() != crate::lookup::Place::Panel;
    let inset = if panel {
        let width = root.side_width(window, cx).unwrap_or_default();
        (root.page_width(window, cx) + width - width.max(theme::FORM_WIDTH)).max(gpui::px(0.))
    } else {
        gpui::px(0.)
    };
    let messages = banner
        .messages
        .into_iter()
        .enumerate()
        .map(|(at, message)| {
            let note = message.choices.iter().any(|choice| {
                matches!(
                    choice.act,
                    BannerAct::CopyDraft {
                        template: false,
                        ..
                    }
                )
            });
            let row = self::message(at, message, copied, cx);
            if note {
                div().pl(inset).child(row).into_any_element()
            } else {
                row
            }
        })
        .collect::<Vec<_>>();
    if messages.is_empty() {
        return None;
    }
    let most = window.viewport_size().height / 3.0;
    Some(
        kit::status::page_notice()
            .max_h(most)
            .child(kit::scroll_column(
                "session-banner",
                kit::v_flex().gap(S).py(XS).children(messages),
            ))
            .into_any_element(),
    )
}

fn message(
    at: usize,
    message: BannerMessage,
    copied: Option<BodyRevision>,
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
        let mut name = None;
        if let BannerAct::AlertRetry {
            session,
            path,
            destination,
            settings_link,
        } = &act
        {
            let clip = crate::sessions::recording_title(path);
            name = Some(format!("{label}: {clip}"));
            shown = shown.detail(kit::secondary_text(clip));
            if let Some(destination) = destination {
                shown = shown.detail(kit::help(destination.clone())).after(
                    super::recordings::preview_button(
                        format!("retry-preview-{at}").into(),
                        *session,
                        cx,
                    ),
                );
            }
            if let Some(link) = settings_link {
                let link = link.clone();
                shown = shown.after(
                    kit::Link::new(format!("retry-settings-{at}"), link.words().to_owned())
                        .small()
                        .wrap()
                        .on_click(kit::clicked(cx, move |root| {
                            root.app.sessions.gv_open_processing_settings(link.clone());
                        })),
                );
            } else if let Some(why) = &blocked {
                shown = shown.after(kit::help(why.clone()));
            }
        }
        let copy = match &act {
            BannerAct::CopyDraft { revision, .. } => Some(copied == Some(*revision)),
            _ => None,
        };
        let id = ElementId::Name(SharedString::from(format!("banner-{at}-{label}")));
        let click = cx.listener(move |root, _, window, cx| {
            let app = &mut root.app;
            if let Some(note) =
                app.sessions
                    .gv_banner_act(act.clone(), &root.ctx, &app.processing, &app.timeline)
            {
                root.pages.sessions.copied_draft = Some(kit::Copied::write(
                    note.revision,
                    note.words.to_string(),
                    window,
                    cx,
                ));
            }
            cx.notify();
        });
        match (kind, copy) {
            (Kind::Dismiss, _) => {
                dismiss = Some(kit::IconButton::new(id, icons::CLOSE, label).on_click(click));
            }
            (Kind::Lose, _) => {
                shown = shown.action(
                    kit::Button::destructive(id, label)
                        .density(theme::Density::Read)
                        .blocked(blocked)
                        .on_click(click),
                );
            }
            (_, Some(copied)) => {
                shown = shown.action(
                    kit::Button::secondary(id, label)
                        .copied(copied)
                        .icon(if copied { icons::OK } else { icons::COPY })
                        .density(theme::Density::Read)
                        .blocked(blocked)
                        .on_click(click),
                );
            }
            _ => {
                let mut button = kit::Button::primary_when(kind == Kind::Primary, id, label);
                if let Some(name) = name {
                    button = button.name(name);
                }
                shown = shown.action(
                    button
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
