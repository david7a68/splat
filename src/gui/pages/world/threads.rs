//! A short task composer. The draft belongs to the entry, campaign and session together.
use super::{SplatRoot, act, on_key, on_words};
use crate::{
    gui::{kit, theme},
    lookup::{Changed, ContentIndex, Item},
    sessions::page::threads::Edit,
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};
use std::collections::HashMap;
use uuid::Uuid;

type Key = (Uuid, Uuid, Uuid);
#[derive(Default)]
pub(super) struct Fields {
    drafts: HashMap<Key, String>,
    focus: Option<Key>,
}

fn add(root: &mut SplatRoot, index: &ContentIndex, key: Key) {
    let Some(words) = root.pages.world.threads.drafts.get(&key) else {
        return;
    };
    if root
        .app
        .sessions
        .change_thread(index, key.1, key.2, Edit::Add(words.clone()))
    {
        root.pages.world.threads.drafts.remove(&key);
        root.app.world_page.reload.add(Changed::Everything);
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let threads = root.app.sessions.open_threads(index)?;
    let id = item.entry.id;
    let at = index.position(id)?;
    let session = threads.session;
    let key = (root.app.campaigns.active_id()?, session, id);
    let mut column =
        kit::v_flex().child(kit::heading(kit::Heading::Section("Open threads"), false));
    let source = format!("{} · {}", threads.label, threads.heading);
    let source_id = threads.source;
    let heading = threads.heading;
    column = column.child(
        kit::Link::new("world-thread-source", source)
            .small()
            .wrap()
            .on_click(act(cx, move |root, _, index, _, _| {
                if let Some(page) = index.position(source_id) {
                    root.app
                        .world_page
                        .press_open(index, page, Some(heading.to_owned()));
                } else {
                    root.app.world_page.reload.add(Changed::Everything);
                }
            })),
    );
    for (at, thread) in threads.on(id).iter().enumerate() {
        let thread = thread.clone();
        column = column.child(
            kit::flex_row()
                .items_start()
                .child(
                    kit::Checkbox::new(("world-thread", at), "", false)
                        .name(format!("Complete {}", thread.words))
                        .on_click(act(cx, move |root, _, index, _, _| {
                            if root.app.sessions.change_thread(
                                index,
                                session,
                                id,
                                Edit::Complete(thread.clone()),
                            ) {
                                root.app.world_page.reload.add(Changed::Everything);
                            }
                        })),
                )
                .child(
                    kit::body_text(threads.on(id)[at].words.clone())
                        .flex_1()
                        .min_w_0(),
                ),
        );
    }
    if let Some(words) = root.pages.world.threads.drafts.get(&key) {
        column = column
            .child(
                kit::TextField::new(("world-thread-text", at), words.clone())
                    .name("Thread")
                    .placeholder("Link the people involved")
                    .focus(root.pages.world.threads.focus.take() == Some(key))
                    .on_change(on_words(cx, move |root, words| {
                        if let Some(field) = root.pages.world.threads.drafts.get_mut(&key) {
                            words.clone_into(field);
                        }
                    }))
                    .on_enter(on_key(cx, move |root, _, index, _, _| {
                        add(root, index, key)
                    }))
                    .on_escape(on_key(cx, move |root, _, _, _, _| {
                        root.pages.world.threads.drafts.remove(&key);
                    })),
            )
            .child(
                kit::wrapping_row()
                    .gap(theme::S)
                    .child(
                        kit::Button::quiet("world-thread-cancel", "Cancel")
                            .line_start()
                            .on_click(kit::clicked(cx, move |root| {
                                root.pages.world.threads.drafts.remove(&key);
                            })),
                    )
                    .child(
                        kit::Button::secondary("world-thread-save", "Save thread")
                            .on_click(act(cx, move |root, _, index, _, _| add(root, index, key))),
                    ),
            );
    } else {
        let link = index.link_to(at);
        if crate::world::stories::is_story(item) && threads.on(id).is_empty() {
            let label = format!("Add to {}", threads.label);
            column = column.child(
                kit::Button::quiet("world-thread-story", label)
                    .line_start()
                    .on_click(act(cx, move |root, _, index, _, _| {
                        if root.app.sessions.change_thread(
                            index,
                            session,
                            id,
                            Edit::Add(link.clone()),
                        ) {
                            root.app.world_page.reload.add(Changed::Everything);
                        }
                    })),
            );
            return Some(column.into_any_element());
        }
        column = column.child(
            kit::Button::quiet("world-thread-add", "Add thread…")
                .line_start()
                .on_click(kit::clicked(cx, move |root| {
                    root.pages
                        .world
                        .threads
                        .drafts
                        .insert(key, format!("{link} "));
                    root.pages.world.threads.focus = Some(key);
                })),
        );
    }
    Some(column.into_any_element())
}
