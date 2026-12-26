//! The open threads of a note, and the draft of a new one, which belongs to the session in play.
use super::{SplatRoot, act, on_key, reader::Host};
use crate::{
    design::{Acts, acts::undo},
    gui::{kit, theme},
    lookup::{Changed, ContentIndex, Item},
    sessions::page::threads::Edit,
    world::{Passage, texts::DraftUse},
};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled};
use splat_content::recovery::{Drafts, Editor, Kind};
use std::collections::BTreeMap;
use uuid::Uuid;

/// A campaign, one of its notes, and the session that gets the thread.
type Key = (Uuid, Uuid, Uuid);

fn object((campaign, note, session): Key) -> String {
    format!("{campaign}/{note}/{session}")
}

fn untouched(words: &str, link: &str) -> bool {
    let words = words.trim();
    words.is_empty() || words == link
}

#[derive(Default)]
pub(crate) struct Fields {
    draft_editor: Editor,
    drafts: BTreeMap<Key, String>,
    pub(crate) acts: Acts<Fields>,
    focus: Option<Key>,
}

impl Fields {
    /// Closes the draft. Words that the DM typed leave an Undo.
    fn close(&mut self, key: Key, name: &str, untouched: bool) {
        let Some(words) = self.drafts.remove(&key).filter(|_| !untouched) else {
            return;
        };
        self.acts
            .discarded(object(key), name, move |fields: &mut Self| {
                if fields.drafts.contains_key(&key) {
                    return Err("Save or discard the new thread first.".into());
                }
                fields.drafts.insert(key, words.clone());
                fields.focus = Some(key);
                Ok(())
            });
    }

    fn of_note(&self, campaign: Uuid, note: Uuid) -> impl Iterator<Item = (Key, &String)> {
        let drafts = self.drafts.iter().map(|(&key, words)| (key, words));
        drafts.filter(move |(key, _)| (key.0, key.1) == (campaign, note))
    }

    pub(super) fn has_field(&self, campaign: Uuid, note: Uuid) -> bool {
        self.of_note(campaign, note).next().is_some()
    }

    pub(super) fn has_draft(&self, campaign: Uuid, note: Uuid, index: &ContentIndex) -> bool {
        self.of_note(campaign, note).any(|(_, words)| {
            index
                .position(note)
                .is_none_or(|at| !untouched(words, &index.link_to(at)))
        })
    }

    /// Whether a result is about a draft of the note.
    pub(super) fn is_of(object: &str, campaign: Uuid, note: Uuid) -> bool {
        object.starts_with(&format!("{campaign}/{note}/"))
    }
}

impl super::State {
    pub(super) fn thread_uses(&self, campaign: Uuid) -> impl Iterator<Item = DraftUse> {
        let drafts = self.threads.drafts.iter();
        drafts
            .filter(move |((owner, ..), words)| *owner == campaign && !words.is_empty())
            .map(|(&(_, note, _), words)| DraftUse::of(None, Some(note), words))
    }

    pub(crate) fn thread_drafts(&self, campaign: Uuid) -> impl Iterator<Item = Key> {
        let keys = self.threads.drafts.keys().copied();
        keys.filter(move |&(owner, ..)| owner == campaign)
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
            root.pages.world.threads.focus = Some(key);
            return;
        }
        let reason = "Restore the World note to edit this thread.";
        let (id, label, shown) = (object(key), name.clone(), words.clone());
        root.review_draft(id, label, reason, shown, move |root| {
            let threads = &mut root.pages.world.threads;
            if threads.drafts.get(&key) != Some(&words) {
                return None;
            }
            threads.close(key, &name, false);
            let id = threads.acts.of(object(key))?.id;
            Some(Box::new(move |root| {
                let threads = &mut root.pages.world.threads;
                undo(threads, |threads| &mut threads.acts, id).is_none()
            }))
        });
    }

    pub(crate) fn recover_threads(&mut self, drafts: &mut Drafts, campaign: Uuid) {
        let fields = &mut self.threads;
        let (draft, saved) =
            drafts.claim::<Vec<(Uuid, Uuid, String)>>(&fields.draft_editor, Kind::WORLD_THREADS);
        for (session, note, words) in saved.unwrap_or_default() {
            let key = (campaign, note, session);
            fields.drafts.entry(key).or_insert(words);
        }
        let active = fields.drafts.iter();
        let active = active.filter(|((owner, ..), _)| *owner == campaign);
        let active: Vec<_> = active
            .map(|(&(_, note, session), words)| (session, note, words))
            .collect();
        draft.changes(drafts, !active.is_empty(), || active);
    }
}

/// Writes a session's threads of a note.
fn change(root: &mut SplatRoot, index: &ContentIndex, (_, note, session): Key, edit: Edit) -> bool {
    let sessions = &mut root.app.sessions;
    let changed = sessions.change_thread(index, session, note, edit);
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
    host: Host,
    item: &Item,
    index: &ContentIndex,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let id = item.entry.id;
    let campaign = root.app.campaigns.active_id()?;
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
                    let target = Passage::Heading(heading.to_owned());
                    host.reader(root).show_passage(None, Some(target));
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
    let key = threads.as_ref().map(|open| (campaign, id, open.session));
    let of_note = root.pages.world.threads.of_note(campaign, id);
    let waiting = of_note.filter(|(draft, _)| Some(*draft) != key);
    let waiting: Vec<_> = waiting.map(|(key, words)| (key, words.clone())).collect();
    if key.is_none() && waiting.is_empty() {
        return None;
    }
    let name = format!("thread on {}", item.entry.name);
    let focus = root
        .pages
        .world
        .threads
        .focus
        .take_if(|key| (key.0, key.1) == (campaign, id));
    let mut column = kit::v_flex()
        .child(kit::group_heading("Open threads", 0, false))
        .children(source);
    for (key, words) in waiting {
        let part = |act: &str| format!("world-thread-{act}-{}", key.2);
        if focus == Some(key) {
            kit::pane_step::request(part("copy").into(), window, cx);
        }
        let (session, help) = match root.app.sessions.gv_labeled_note(key.2) {
            Some((_, label)) => {
                let help = format!("Play {label} to edit this thread.");
                (label, help)
            }
            None => (
                format!("missing session {}", key.2),
                "Restore the session to edit this thread.".into(),
            ),
        };
        let name = format!("{name} in {session}");
        let said = format!("Unfinished thread for {session}: {words}");
        let discard = kit::Button::quiet(part("discard"), "Discard")
            .density(crate::gui::theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.pages.world.threads.close(key, &name, false);
            }));
        let message = kit::Message::new(kit::Tone::Warning, said).detail(kit::secondary_text(help));
        column = column
            .child(message.copy_draft(part("copy"), words).action(discard))
            .child(kit::gap(theme::S));
    }
    let Some(key) = key else {
        return Some(column.into_any_element());
    };
    for (at, thread) in open.iter().enumerate() {
        let target = thread.clone();
        column = column.child(
            kit::Checkbox::new(("world-thread", at), thread.words.clone(), false)
                .name(format!("Complete {}", thread.words))
                .of_line(thread.words.clone())
                .on_click(act(cx, move |root, _, index, _, _| {
                    change(root, index, key, Edit::Complete(target.clone()));
                })),
        );
    }
    let fields = &mut root.pages.world.threads;
    let Some(words) = fields.drafts.get(&key).cloned() else {
        let button = if crate::world::stories::is_story(item) && open.is_empty() {
            let label = threads.map_or_else(String::new, |threads| threads.label.clone());
            kit::Button::quiet("world-thread-story", format!("Add to {label}")).on_click(act(
                cx,
                move |root, _, index, _, _| {
                    change(root, index, key, Edit::Add(link.clone()));
                },
            ))
        } else {
            kit::Button::quiet("world-thread-add", "Add thread…").on_click(kit::clicked(
                cx,
                move |root| {
                    let threads = &mut root.pages.world.threads;
                    threads.acts.changed(object(key));
                    threads.drafts.insert(key, format!("{link} "));
                    threads.focus = Some(key);
                },
            ))
        };
        let add = kit::button::flush_line([button]);
        return Some(column.child(add).into_any_element());
    };
    let untouched = untouched(&words, &link);
    let name = match &threads {
        Some(open) if root.app.sessions.shares_label(open.session) => {
            format!("{name} in {}", open.label)
        }
        _ => name,
    };
    let discard = if untouched { "Cancel" } else { "Discard" };
    let discard = kit::Button::quiet("world-thread-discard", discard)
        .name(format!("{discard} {name}"))
        .on_click(kit::clicked(cx, move |root| {
            root.pages.world.threads.close(key, &name, untouched)
        }));
    let save = kit::Button::secondary("world-thread-save", "Save thread")
        .on_click(act(cx, move |root, _, index, _, _| add(root, index, key)));
    let editor = format!("world-thread-{campaign}-{id}-{}", key.2);
    let editor = host.id(gpui::ElementId::Name(editor.into()));
    let field = kit::TextField::new(editor, words)
        .name("Thread")
        .placeholder("Link the people involved")
        .focus(focus == Some(key))
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            if let Some(field) = root.pages.world.threads.drafts.get_mut(&key) {
                words.clone_into(field);
            }
        }))
        .on_enter(on_key(cx, move |root, _, index, _, _| {
            add(root, index, key)
        }));
    let leave = on_key(cx, move |root, _, _, window, cx| {
        if untouched {
            root.pages.world.threads.close(key, "", true);
        }
        kit::pane_step::leave(&root.focus, window, cx);
    });
    let form = kit::pane_step::form(Default::default(), leave)
        .on_action(act::<crate::gui::Save>(cx, move |root, _, index, _, _| {
            add(root, index, key)
        }))
        .gap(theme::S)
        .child(field);
    let actions = kit::button::form_actions(discard, save);
    Some(column.child(form.child(actions)).into_any_element())
}
