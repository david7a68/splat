//! A short task composer. The draft belongs to the entry, campaign and session together.
use super::{SplatRoot, act, on_key, on_words};
use crate::{
    gui::{kit, theme},
    lookup::{Changed, ContentIndex, Item},
    sessions::page::threads::Edit,
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};
use splat_content::recovery::Drafts;
use std::collections::BTreeMap;
use uuid::Uuid;

type Key = (Uuid, Uuid, Uuid);
#[derive(Default)]
pub(super) struct Fields {
    drafts: BTreeMap<Key, String>,
    focus: Option<Key>,
}

impl super::State {
    pub(crate) fn recover_threads(&mut self, drafts: &mut Drafts, campaign: Uuid) {
        const KEY: &str = "world-threads";
        let fields = &mut self.threads.drafts;
        if let Some(saved) = drafts.restore::<Vec<(Uuid, Uuid, String)>>(KEY) {
            for (session, entry, words) in saved {
                fields.entry((campaign, session, entry)).or_insert(words);
            }
        }
        let active: Vec<_> = fields
            .iter()
            .filter_map(|(&(owner, session, entry), words)| {
                (owner == campaign).then_some((session, entry, words))
            })
            .collect();
        drafts.keep(KEY, (!active.is_empty()).then_some(active));
    }
}

fn change(root: &mut SplatRoot, index: &ContentIndex, key: Key, edit: Edit) -> bool {
    let (campaign, session, entry) = key;
    let changed = root.app.campaigns.active_id() == Some(campaign)
        && root.app.sessions.change_thread(index, session, entry, edit);
    if changed {
        root.app.world_page.reload.add(Changed::Everything);
    }
    changed
}

fn add(root: &mut SplatRoot, index: &ContentIndex, key: Key) {
    if let Some(words) = root.pages.world.threads.drafts.get(&key).cloned()
        && change(root, index, key, Edit::Add(words))
    {
        root.pages.world.threads.drafts.remove(&key);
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
    let key = (root.app.campaigns.active_id()?, threads.session, id);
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
    let open = threads.on(id);
    for (at, thread) in open.iter().enumerate() {
        let target = thread.clone();
        column = column.child(
            kit::flex_row()
                .items_start()
                .child(
                    kit::Checkbox::new(("world-thread", at), "", false)
                        .name(format!("Complete {}", thread.words))
                        .on_click(act(cx, move |root, _, index, _, _| {
                            change(root, index, key, Edit::Complete(target.clone()));
                        })),
                )
                .child(kit::body_text(thread.words.clone()).flex_1().min_w_0()),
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
        if crate::world::stories::is_story(item) && open.is_empty() {
            let label = format!("Add to {}", threads.label);
            column = column.child(
                kit::Button::quiet("world-thread-story", label)
                    .line_start()
                    .on_click(act(cx, move |root, _, index, _, _| {
                        change(root, index, key, Edit::Add(link.clone()));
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
