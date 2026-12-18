//! A short task composer. The draft belongs to the entry, campaign and session together.
use super::{SplatRoot, act, on_key, on_words};
use crate::{
    design::{
        self,
        outcome::{Messages, PaneFrame},
    },
    gui::{kit, theme},
    lookup::{Changed, ContentIndex, Item},
    sessions::page::threads::Edit,
};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled};
use splat_content::recovery::Drafts;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Keep a note's drafts together for the reader, including those from earlier sessions.
type Key = (Uuid, Uuid, Uuid); // campaign, entry, session

#[derive(Clone, PartialEq, Eq)]
struct Owner {
    note: (Uuid, Uuid),
    session: Uuid,
}

impl From<Key> for Owner {
    fn from((campaign, id, session): Key) -> Self {
        Self {
            note: (campaign, id),
            session,
        }
    }
}

design::results::result_scope!(Owner, note: (Uuid, Uuid));

struct Discarded {
    key: Key,
    words: String,
    label: String,
}

impl design::results::Kept for Discarded {
    type Owner = Owner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> Owner {
        self.key.into()
    }
}

#[derive(Default)]
pub(super) struct Fields {
    draft_editor: splat_content::recovery::Editor,
    drafts: BTreeMap<Key, String>,
    discarded: design::Results<Owner, Discarded>,
    rows: design::results::FooterIndex<(Uuid, Uuid)>,
    focus: Option<Key>,
    copied: Option<kit::Copied<Key>>,
}

impl Fields {
    pub(super) fn messages<'f>(
        &self,
        campaign: Uuid,
        id: Uuid,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, crate::world::FooterAct>,
    ) {
        let rows = self.rows.positions(&self.discarded, (campaign, id));
        for shown in self.discarded.visible(frame, &rows) {
            messages.kept(shown.outcome(frame, |draft| {
                crate::world::discarded_outcome(
                    &draft.label,
                    crate::world::FooterAct::UndoThreadDraft,
                )
            }));
        }
    }

    fn discard(
        &mut self,
        key: Key,
        expected: &str,
        label: String,
    ) -> Option<design::results::Ticket> {
        if self.drafts.get(&key)?.as_str() != expected {
            return None;
        }
        let words = self.drafts.remove(&key)?;
        Some(
            self.discarded
                .record_ticketed(Discarded { key, words, label }),
        )
    }

    pub(super) fn undo_discard(
        &mut self,
        campaign: Uuid,
        id: Uuid,
        ticket: design::results::Ticket,
    ) -> bool {
        if let Ok((draft, ())) = self
            .discarded
            .undo(&ticket, &(campaign, id))
            .apply(|draft| {
                (!self.drafts.contains_key(&draft.key))
                    .then_some(())
                    .ok_or(())
            })
        {
            self.drafts.insert(draft.key, draft.words);
            self.copied = None;
            self.focus = Some(draft.key);
            return true;
        }
        false
    }

    pub(super) fn has_draft(&self, campaign: Uuid, id: Uuid) -> bool {
        self.drafts
            .range((campaign, id, Uuid::nil())..=(campaign, id, Uuid::max()))
            .next()
            .is_some()
    }
}

impl super::State {
    pub(super) fn thread_protects(
        &self,
        campaign: &crate::persistence::Campaign,
        sessions: &mut crate::sessions::page::Sessions,
        target: &crate::world::creation::Target,
    ) -> bool {
        self.threads
            .drafts
            .iter()
            .any(|(&(owner, entry, session), words)| {
                if owner != campaign.id || words.is_empty() {
                    return false;
                }
                let path = sessions
                    .gv_note_of(session)
                    .map(|note| crate::world::indexed_path(&campaign.path, &note.path));
                entry == target.id || target.linked(path.as_deref().unwrap_or_default(), words)
            })
    }

    pub(crate) fn thread_drafts(&self, campaign: Uuid) -> impl Iterator<Item = (Uuid, Uuid)> {
        self.threads
            .drafts
            .keys()
            .filter_map(move |&(owner, entry, session)| {
                (owner == campaign).then_some((entry, session))
            })
    }

    pub(crate) fn resume_thread(root: &mut SplatRoot, key: Key, missing: bool, title: &str) {
        let (campaign, entry, session) = key;
        let Some(words) = root.pages.world.threads.drafts.get(&key) else {
            return;
        };
        // A stale press must not switch between opening the editor and a review.
        let available = root
            .app
            .lookup
            .index()
            .is_some_and(|index| index.position(entry).is_some());
        if available == missing {
            return;
        }
        if available {
            root.app.page = crate::Page::World;
            root.app.world_page.press_note(entry);
            root.pages.world.hide_connections = false;
            root.pages.world.threads.focus = Some(key);
            return;
        }
        let label = title.to_owned();
        let words = words.clone();
        root.review_draft(
            crate::gui::DraftId::Thread(entry, session),
            label.clone(),
            "Restore the World note to edit this thread.".into(),
            words.clone(),
            move |root| {
                if root.app.lookup.index()?.position(entry).is_some() {
                    return None;
                }
                let ticket = root
                    .pages
                    .world
                    .threads
                    .discard(key, &words, label.clone())?;
                let ticket = std::rc::Rc::new(std::cell::RefCell::new(Some(ticket)));
                let current = ticket.clone();
                Some(crate::gui::DiscardedDraft::new(
                    move |_, pages| {
                        current.borrow().as_ref().is_some_and(|ticket| {
                            pages.world.threads.discarded.get_by(ticket).is_some()
                        })
                    },
                    move |_, pages| {
                        ticket.take().is_some_and(|ticket| {
                            pages.world.threads.undo_discard(campaign, entry, ticket)
                        })
                    },
                ))
            },
        );
    }

    pub(crate) fn recover_threads(&mut self, drafts: &mut Drafts, campaign: Uuid) {
        let fields = &mut self.threads.drafts;
        let (draft, draft_work) = drafts.claim::<Vec<(Uuid, Uuid, String)>>(
            &self.threads.draft_editor,
            splat_content::recovery::Kind::WORLD_THREADS,
        );
        if let Some(saved) = draft_work {
            for (session, entry, words) in saved {
                fields.entry((campaign, entry, session)).or_insert(words);
            }
        }
        let active: Vec<_> = fields
            .iter()
            .filter_map(|(&(owner, entry, session), words)| {
                (owner == campaign).then_some((session, entry, words))
            })
            .collect();
        draft.changes(drafts, !active.is_empty(), || active);
    }
}

fn change(root: &mut SplatRoot, index: &ContentIndex, key: Key, edit: Edit) -> bool {
    let (campaign, entry, session) = key;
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

fn discard_thread(key: Key, words: &str, label: &str, cx: &Context<SplatRoot>) -> kit::Button {
    let (campaign, id, session) = key;
    let control =
        gpui::ElementId::Name(format!("world-thread-discard-{campaign}-{id}-{session}").into());
    let expected = words.to_owned();
    let name = format!("Discard thread draft from {label}");
    let label = format!("thread from {label}");
    kit::Button::quiet(control, "Discard")
        .name(name)
        .on_click(kit::clicked(cx, move |root| {
            root.pages
                .world
                .threads
                .discard(key, &expected, label.clone());
        }))
}

pub(super) fn render(
    root: &mut SplatRoot,
    host: super::reader::Host,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let campaign = root.app.campaigns.active_id()?;
    let threads = root.app.sessions.open_threads(index);
    let id = item.entry.id;
    let at = index.position(id)?;
    let source_link = |threads: &crate::sessions::page::threads::Threads,
                       cx: &mut Context<SplatRoot>| {
        let source = threads.source;
        let heading = threads.heading;
        kit::Link::new(
            host.id("world-thread-source"),
            format!("{} · {heading}", threads.label),
        )
        .wrap()
        .small()
        .on_click(act(cx, move |root, _, index, _, _| {
            if let Some(page) = index.position(source) {
                host.reader(root).show_heading(Some(heading.to_owned()));
                host.take_nav(root, crate::world::Nav::Item(page), index);
            } else {
                root.app.world_page.reload.add(Changed::Everything);
            }
        }))
    };
    if host == super::reader::Host::Lookup {
        let threads = threads?;
        let open = threads.on(id);
        return (!open.is_empty()).then(|| {
            kit::v_flex()
                .child(kit::group_heading("Open threads", open.len(), false))
                .child(source_link(&threads, cx))
                .children(
                    open.iter()
                        .map(|thread| kit::body_text(thread.words.clone())),
                )
                .into_any_element()
        });
    }
    let current = threads.as_ref().map(|threads| threads.session);
    let mut pending = root
        .pages
        .world
        .threads
        .drafts
        .range((campaign, id, Uuid::nil())..=(campaign, id, Uuid::max()))
        .filter(|(key, _)| Some(key.2) != current)
        .peekable();
    let has_pending = pending.peek().is_some();
    if threads.is_none() && !has_pending {
        return None;
    }
    let mut column = kit::v_flex().child(kit::group_heading("Open threads", 0, false));
    for (&key, words) in pending {
        let (_, _, session) = key;
        let copy_id = format!("world-thread-copy-{campaign}-{id}-{session}");
        let label = root
            .app
            .sessions
            .gv_note_of(session)
            .map_or_else(|| "Unavailable session".to_owned(), |note| note.label());
        let text = words.clone();
        let copied = root
            .pages
            .world
            .threads
            .copied
            .as_ref()
            .and_then(kit::Copied::owner)
            == Some(&key);
        let copy = kit::Button::secondary(gpui::ElementId::Name(copy_id.into()), "Copy thread")
            .copied(copied)
            .name(format!("Copy thread from {label}"))
            .on_click(cx.listener(move |root, _, window, cx| {
                root.pages.world.threads.copied =
                    Some(kit::Copied::write(key, text.clone(), window, cx));
                cx.notify();
            }));
        let discard = discard_thread(key, words, &label, cx);
        column = column
            .child(kit::secondary_text(format!("Draft · {label}")))
            .child(kit::body_text(words.clone()))
            .child(kit::button::line([copy, discard]));
    }
    let Some(threads) = threads else {
        return Some(column.into_any_element());
    };
    if has_pending {
        column = column.child(kit::rule().my(theme::S));
    }
    let key = (campaign, id, threads.session);
    column = column.child(source_link(&threads, cx));
    let open = threads.on(id);
    for (at, thread) in open.iter().enumerate() {
        let target = thread.clone();
        column = column.child(
            kit::Checkbox::new(("world-thread", at), thread.words.clone(), false)
                .name(format!("Complete {}", thread.words))
                .on_click(act(cx, move |root, _, index, _, _| {
                    change(root, index, key, Edit::Complete(target.clone()));
                })),
        );
    }
    if let Some(words) = root.pages.world.threads.drafts.get(&key) {
        let editor = format!("world-thread-{campaign}-{id}-{}", threads.session);
        let link = index.link_to(at);
        let untouched = words.trim().is_empty() || words.trim() == link;
        let discard = if untouched {
            let expected = words.clone();
            kit::Button::quiet("world-thread-cancel", "Cancel").on_click(kit::clicked(
                cx,
                move |root| {
                    let drafts = &mut root.pages.world.threads.drafts;
                    if drafts.get(&key) == Some(&expected) {
                        drafts.remove(&key);
                    }
                },
            ))
        } else {
            discard_thread(key, words, &threads.label, cx)
        };
        column = column
            .child(
                gpui::div()
                    .on_action(act::<crate::gui::Save>(cx, move |root, _, index, _, _| {
                        add(root, index, key)
                    }))
                    .child(
                        kit::TextField::new(gpui::ElementId::Name(editor.into()), words.clone())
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
                            .on_escape(on_key(cx, move |root, _, _, window, cx| {
                                let drafts = &mut root.pages.world.threads.drafts;
                                if drafts
                                    .get(&key)
                                    .is_some_and(|s| s.trim().is_empty() || s.trim() == link)
                                {
                                    drafts.remove(&key);
                                }
                                window.focus(&root.focus, cx);
                            })),
                    ),
            )
            .child(kit::button::form_actions(
                discard,
                kit::Button::secondary("world-thread-save", "Save thread")
                    .on_click(act(cx, move |root, _, index, _, _| add(root, index, key))),
            ));
    } else {
        let link = index.link_to(at);
        if crate::world::stories::is_story(item) && open.is_empty() {
            let label = format!("Add to {}", threads.label);
            column = column.child(kit::button::line([kit::Button::quiet(
                "world-thread-story",
                label,
            )
            .on_click(act(cx, move |root, _, index, _, _| {
                change(root, index, key, Edit::Add(link.clone()));
            }))]));
            return Some(column.into_any_element());
        }
        column = column.child(kit::button::line([kit::Button::quiet(
            "world-thread-add",
            "Add thread…",
        )
        .on_click(kit::clicked(cx, move |root| {
            root.pages
                .world
                .threads
                .discarded
                .owner_changed(&key.into());
            root.pages
                .world
                .threads
                .drafts
                .insert(key, format!("{link} "));
            root.pages.world.threads.copied = None;
            root.pages.world.threads.focus = Some(key);
        }))]));
    }
    Some(column.into_any_element())
}
