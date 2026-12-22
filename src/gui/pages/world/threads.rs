//! The open threads of a note, and the draft of a new one, which goes to the session that is open.
use super::{SplatRoot, act, on_key, on_words, reader::Host};
use crate::{
    design::{Acts, acts::undo},
    gui::kit,
    lookup::{Changed, ContentIndex, Item},
    sessions::page::threads::Edit,
    world::texts::DraftUse,
};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement};
use splat_content::recovery::{Drafts, Editor, Kind};
use std::collections::BTreeMap;
use uuid::Uuid;

/// A campaign and one of its notes.
type Key = (Uuid, Uuid);

pub(super) fn object((campaign, note): Key) -> String {
    format!("{campaign}/{note}")
}

#[derive(Default)]
pub(super) struct Fields {
    draft_editor: Editor,
    drafts: BTreeMap<Key, String>,
    pub(super) acts: Acts<Fields>,
    focus: bool,
}

impl Fields {
    /// Closes the draft. Words that the DM typed leave an Undo.
    fn close(&mut self, key: Key, name: &str, untouched: bool) {
        let Some(words) = self.drafts.remove(&key).filter(|_| !untouched) else {
            return;
        };
        self.acts.done(
            object(key),
            format!("Discarded the draft of “{name}”."),
            format!("Undo discard of {name}"),
            move |fields: &mut Self| {
                if fields.drafts.contains_key(&key) {
                    return Err("Save or discard the new thread first.".into());
                }
                fields.drafts.insert(key, words.clone());
                fields.focus = true;
                Ok(())
            },
        );
    }

    pub(super) fn has_draft(&self, campaign: Uuid, id: Uuid) -> bool {
        self.drafts.contains_key(&(campaign, id))
    }
}

impl super::State {
    pub(super) fn thread_uses(&self, campaign: Uuid) -> impl Iterator<Item = DraftUse> {
        let drafts = self.threads.drafts.iter();
        drafts
            .filter(move |((owner, _), words)| *owner == campaign && !words.is_empty())
            .map(|(&(_, note), words)| DraftUse::of(None, Some(note), words))
    }

    pub(crate) fn thread_drafts(&self, campaign: Uuid) -> impl Iterator<Item = Uuid> {
        let keys = self.threads.drafts.keys();
        keys.filter_map(move |&(owner, note)| (owner == campaign).then_some(note))
    }

    /// Goes to the draft, or shows its words when the note is gone.
    pub(crate) fn resume_thread(root: &mut SplatRoot, key: Key, name: String) {
        let position = |root: &SplatRoot| root.app.lookup.index()?.position(key.1);
        let Some(words) = root.pages.world.threads.drafts.get(&key).cloned() else {
            return;
        };
        if position(root).is_some() {
            root.app.page = crate::Page::World;
            root.app.world_page.press_note(key.1);
            root.pages.world.hide_connections = false;
            root.pages.world.threads.focus = true;
            return;
        }
        let reason = "Restore the World note to edit this thread.";
        root.review_draft(
            object(key),
            name.clone(),
            reason,
            words.clone(),
            move |root| {
                let threads = &mut root.pages.world.threads;
                if threads.drafts.get(&key) != Some(&words) {
                    return None;
                }
                threads.close(key, &name, false);
                let id = threads.acts.of(object(key))?.id;
                Some(Box::new(move |root| {
                    let threads = &mut root.pages.world.threads;
                    let left = |threads: &Fields| {
                        let act = threads.acts.of(object(key));
                        act.is_some_and(|act| act.id == id)
                    };
                    let was_left = left(threads);
                    undo(threads, |threads| &mut threads.acts, id);
                    was_left && !left(threads)
                }))
            },
        );
    }

    /// The saved form names the session of each draft too, and an older file can hold two for a note.
    pub(crate) fn recover_threads(&mut self, drafts: &mut Drafts, campaign: Uuid) {
        let fields = &mut self.threads;
        let (draft, saved) =
            drafts.claim::<Vec<(Uuid, Uuid, String)>>(&fields.draft_editor, Kind::WORLD_THREADS);
        for (_, note, words) in saved.unwrap_or_default() {
            fields
                .drafts
                .entry((campaign, note))
                .and_modify(|held| *held = format!("{held} {words}"))
                .or_insert(words);
        }
        let active: Vec<_> = fields
            .drafts
            .iter()
            .filter(|((owner, _), _)| *owner == campaign)
            .map(|(&(_, note), words)| (Uuid::nil(), note, words))
            .collect();
        draft.changes(drafts, !active.is_empty(), || active);
    }
}

/// Writes the open session's threads of a note.
fn change(root: &mut SplatRoot, index: &ContentIndex, note: Uuid, edit: Edit) -> bool {
    let session = root
        .app
        .sessions
        .open_threads(index)
        .map(|open| open.session);
    let changed =
        session.is_some_and(|session| root.app.sessions.change_thread(index, session, note, edit));
    if changed {
        root.app.world_page.reload.add(Changed::Everything);
    }
    changed
}

fn add(root: &mut SplatRoot, index: &ContentIndex, key: Key) {
    if let Some(words) = root.pages.world.threads.drafts.get(&key).cloned()
        && change(root, index, key.1, Edit::Add(words))
    {
        root.pages.world.threads.drafts.remove(&key);
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let id = item.entry.id;
    let key = (root.app.campaigns.active_id()?, id);
    let link = index.link_to(index.position(id)?);
    let threads = root.app.sessions.open_threads(index);
    let open = threads.as_ref().map(|threads| threads.on(id));
    let open = open.unwrap_or_default();
    let source = threads.as_ref().map(|threads| {
        let (source, heading) = (threads.source, threads.heading);
        let words = format!("{} · {heading}", threads.label);
        kit::Link::new(host.id("world-thread-source"), words)
            .wrap()
            .small()
            .on_click(act(cx, move |root, _, index, _, _| {
                if let Some(page) = index.position(source) {
                    host.reader(root).show_heading(Some(heading.to_owned()));
                    host.go(root, index, page);
                } else {
                    root.app.world_page.reload.add(Changed::Everything);
                }
            }))
    });
    if host == Host::Lookup {
        let rows = open
            .iter()
            .map(|thread| kit::body_text(thread.words.clone()));
        return (!open.is_empty()).then(|| {
            kit::v_flex()
                .child(kit::group_heading("Open threads", open.len(), false))
                .children(source)
                .children(rows)
                .into_any_element()
        });
    }
    let fields = &mut root.pages.world.threads;
    let draft = fields.drafts.get(&key).cloned();
    if threads.is_none() && draft.is_none() {
        return None;
    }
    let mut column = kit::v_flex()
        .child(kit::group_heading("Open threads", 0, false))
        .children(source);
    for (at, thread) in open.iter().enumerate() {
        let target = thread.clone();
        column = column.child(
            kit::Checkbox::new(("world-thread", at), thread.words.clone(), false)
                .name(format!("Complete {}", thread.words))
                .on_click(act(cx, move |root, _, index, _, _| {
                    change(root, index, id, Edit::Complete(target.clone()));
                })),
        );
    }
    let Some(words) = draft else {
        let button = if crate::world::stories::is_story(item) && open.is_empty() {
            let label = threads.map_or_else(String::new, |threads| threads.label.clone());
            kit::Button::quiet("world-thread-story", format!("Add to {label}")).on_click(act(
                cx,
                move |root, _, index, _, _| {
                    change(root, index, id, Edit::Add(link.clone()));
                },
            ))
        } else {
            kit::Button::quiet("world-thread-add", "Add thread…").on_click(kit::clicked(
                cx,
                move |root| {
                    let threads = &mut root.pages.world.threads;
                    threads.acts.changed(object(key));
                    threads.drafts.insert(key, format!("{link} "));
                    threads.focus = true;
                },
            ))
        };
        return Some(column.child(kit::button::line([button])).into_any_element());
    };
    let focus = std::mem::take(&mut fields.focus);
    let untouched = words.trim().is_empty() || words.trim() == link;
    let name = format!("thread on {}", item.entry.name);
    let discard = if untouched { "Cancel" } else { "Discard" };
    let discard = kit::Button::quiet("world-thread-discard", discard)
        .name(format!("{discard} {name}"))
        .on_click(kit::clicked(cx, move |root| {
            root.pages.world.threads.close(key, &name, untouched)
        }));
    let blocked = threads.is_none().then_some("Open a session first.");
    let save = kit::Button::secondary("world-thread-save", "Save thread")
        .blocked(blocked)
        .on_click(act(cx, move |root, _, index, _, _| add(root, index, key)));
    let editor = format!("world-thread-{}-{id}", key.0);
    let field = kit::TextField::new(gpui::ElementId::Name(editor.into()), words)
        .name("Thread")
        .placeholder("Link the people involved")
        .focus(focus)
        .on_change(on_words(cx, move |root, words| {
            if let Some(field) = root.pages.world.threads.drafts.get_mut(&key) {
                words.clone_into(field);
            }
        }))
        .on_enter(on_key(cx, move |root, _, index, _, _| {
            add(root, index, key)
        }))
        .on_escape(on_key(cx, move |root, _, _, window, cx| {
            if untouched {
                root.pages.world.threads.close(key, "", true);
            }
            window.focus(&root.focus, cx);
        }));
    let field = gpui::div()
        .on_action(act::<crate::gui::Save>(cx, move |root, _, index, _, _| {
            add(root, index, key)
        }))
        .child(field);
    let actions = kit::button::form_actions(discard, save);
    Some(column.child(field).child(actions).into_any_element())
}
