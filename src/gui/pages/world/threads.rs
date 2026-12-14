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
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};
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
    drafts: BTreeMap<Key, String>,
    discarded: design::Results<Owner, Discarded>,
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
        for shown in self.discarded.newest_first(&(campaign, id)) {
            messages.kept(shown.outcome(frame, |draft| {
                crate::world::discarded_outcome(
                    &draft.label,
                    crate::world::FooterAct::UndoThreadDraft,
                )
            }));
        }
    }

    pub(super) fn undo_discard(
        &mut self,
        campaign: Uuid,
        id: Uuid,
        ticket: design::results::Ticket,
    ) {
        if let Ok((draft, ())) = self.discarded.undo_by(ticket, |draft| {
            ((draft.key.0, draft.key.1) == (campaign, id) && !self.drafts.contains_key(&draft.key))
                .then_some(())
                .ok_or(())
        }) {
            self.drafts.insert(draft.key, draft.words);
            self.copied = None;
            self.focus = Some(draft.key);
        }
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

    pub(crate) fn recover_threads(&mut self, drafts: &mut Drafts, campaign: Uuid) {
        const KEY: &str = "world-threads";
        let fields = &mut self.threads.drafts;
        if let Some(saved) = drafts.restore::<Vec<(Uuid, Uuid, String)>>(KEY) {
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
        drafts.keep(KEY, (!active.is_empty()).then_some(active));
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
            let fields = &mut root.pages.world.threads;
            if fields.drafts.get(&key) == Some(&expected)
                && let Some(words) = fields.drafts.remove(&key)
            {
                fields.discarded.record(Discarded {
                    key,
                    words,
                    label: label.clone(),
                });
            }
        }))
}

pub(super) fn render(
    root: &mut SplatRoot,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let campaign = root.app.campaigns.active_id()?;
    let threads = root.app.sessions.open_threads(index);
    let id = item.entry.id;
    let at = index.position(id)?;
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
        let copy = kit::Button::secondary(
            gpui::ElementId::Name(copy_id.into()),
            if copied { "Copied" } else { "Copy thread" },
        )
        .name(format!("Copy thread from {label}"))
        .reserve_label("Copy thread")
        .on_click(cx.listener(move |root, _, window, cx| {
            root.pages.world.threads.copied =
                Some(kit::Copied::write(key, text.clone(), window, cx));
            cx.notify();
        }));
        let discard = discard_thread(key, words, &label, cx);
        column = column
            .child(kit::secondary_text(format!("Draft · {label}")))
            .child(kit::body_text(words.clone()))
            .child(kit::wrapping_row().gap(theme::L).child(copy).child(discard));
    }
    let Some(threads) = threads else {
        return Some(column.into_any_element());
    };
    if has_pending {
        column = column.child(kit::rule().my(theme::S));
    }
    let key = (campaign, id, threads.session);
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
            kit::Button::quiet("world-thread-cancel", "Cancel")
                .on_click(kit::clicked(cx, move |root| {
                    let drafts = &mut root.pages.world.threads.drafts;
                    if drafts.get(&key) == Some(&expected) {
                        drafts.remove(&key);
                    }
                }))
                .into_any_element()
        } else {
            discard_thread(key, words, &threads.label, cx).into_any_element()
        };
        column = column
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
                        .discarded
                        .owner_changed(&key.into());
                    root.pages
                        .world
                        .threads
                        .drafts
                        .insert(key, format!("{link} "));
                    root.pages.world.threads.copied = None;
                    root.pages.world.threads.focus = Some(key);
                })),
        );
    }
    Some(column.into_any_element())
}
