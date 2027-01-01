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

/// The DM can type exactly the link that the editor suggests.
enum Field {
    Suggested,
    Edited(String),
}

impl Field {
    fn draft(&self) -> Option<&String> {
        match self {
            Self::Edited(words) if !words.trim().is_empty() => Some(words),
            _ => None,
        }
    }

    fn words(&self, index: &ContentIndex, note: Uuid) -> Option<String> {
        Some(match self {
            Self::Suggested => format!("{} ", index.link_to(index.position(note)?)),
            Self::Edited(words) => words.clone(),
        })
    }
}

#[derive(Default)]
pub(crate) struct Fields {
    draft_editor: Editor,
    open: BTreeMap<Key, Field>,
    pub(crate) acts: Acts<Fields>,
    focus: Option<Key>,
}

impl Fields {
    /// Closes the draft. Words that the DM typed leave an Undo.
    fn close(&mut self, key: Key, name: &str) {
        let Some(words) = self
            .open
            .remove(&key)
            .and_then(|field| field.draft().cloned())
        else {
            return;
        };
        self.acts
            .discarded(object(key), name, move |fields: &mut Self| {
                if matches!(fields.open.get(&key), Some(Field::Edited(_))) {
                    return Err("Save or discard the new thread first.".into());
                }
                fields.open.insert(key, Field::Edited(words.clone()));
                fields.focus = Some(key);
                Ok(())
            });
    }

    fn drafts(&self, campaign: Uuid, note: Option<Uuid>) -> impl Iterator<Item = (Key, &String)> {
        let start = (campaign, note.unwrap_or_else(Uuid::nil), Uuid::nil());
        let end = (campaign, note.unwrap_or_else(Uuid::max), Uuid::max());
        self.open
            .range(start..=end)
            .filter_map(|(&key, field)| Some((key, field.draft()?)))
    }

    pub(super) fn has_draft(&self, campaign: Uuid, note: Uuid) -> bool {
        self.drafts(campaign, Some(note)).next().is_some()
    }

    /// Whether a result is about a draft of the note.
    pub(super) fn is_of(object: &str, campaign: Uuid, note: Uuid) -> bool {
        object.starts_with(&format!("{campaign}/{note}/"))
    }
}

impl super::State {
    pub(super) fn thread_uses(&self, campaign: Uuid) -> impl Iterator<Item = DraftUse> {
        self.threads
            .drafts(campaign, None)
            .map(|((_, note, _), words)| DraftUse::of(None, Some(note), words))
    }

    pub(crate) fn thread_drafts(&self, campaign: Uuid) -> impl Iterator<Item = Key> {
        self.threads.drafts(campaign, None).map(|(key, _)| key)
    }

    /// Goes to the draft, or shows its words when the note is gone.
    pub(crate) fn resume_thread(root: &mut SplatRoot, key: Key, name: String) {
        let position = |root: &SplatRoot| root.app.lookup.index()?.position(key.1);
        let fields = &root.pages.world.threads;
        let Some(words) = fields.open.get(&key).and_then(Field::draft).cloned() else {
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
            if threads.open.get(&key).and_then(Field::draft) != Some(&words) {
                return None;
            }
            threads.close(key, &name);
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
            // Older drafts do not record who supplied a link. Keep their exact words.
            if !matches!(fields.open.get(&key), Some(Field::Edited(_))) {
                fields.open.insert(key, Field::Edited(words));
            }
        }
        let active: Vec<_> = fields
            .drafts(campaign, None)
            .map(|((_, note, session), words)| (session, note, words))
            .collect();
        draft.changes(drafts, !active.is_empty(), || active);
    }
}

/// Writes a session's threads of a note.
fn change(root: &mut SplatRoot, index: &ContentIndex, key: Key, edit: Edit) {
    let adding = matches!(edit, Edit::Add(_));
    if root.app.sessions.change_thread(index, key.2, key.1, edit) && adding {
        let fields = &mut root.pages.world.threads;
        fields.acts.changed(object(key));
        fields.open.remove(&key);
    }
}

fn add(root: &mut SplatRoot, index: &ContentIndex, key: Key) {
    let fields = &root.pages.world.threads;
    if let Some(words) = fields
        .open
        .get(&key)
        .and_then(|field| field.words(index, key.1))
    {
        change(root, index, key, Edit::Add(words));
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
    let at = index.position(id)?;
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
    let of_note = root.pages.world.threads.drafts(campaign, Some(id));
    let waiting = of_note.filter(|(draft, _)| Some(*draft) != key);
    let waiting: Vec<_> = waiting.map(|(key, words)| (key, words.clone())).collect();
    if key.is_none() && waiting.is_empty() {
        return None;
    }
    let name = format!("thread on {}", index.shown_name(at));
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
            Some((note, label)) if !note.also.is_empty() => (
                label,
                "Several files share this session ID. On the Session page, choose which file keeps the session history.".into(),
            ),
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
        let copy = format!("Copy my draft of {name}");
        let discard = kit::Button::quiet(part("discard"), "Discard")
            .name(format!("Discard {name}"))
            .density(crate::gui::theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.pages.world.threads.close(key, &name);
            }));
        let message = kit::Message::new(kit::Tone::Warning, said).detail(kit::secondary_text(help));
        column = column
            .child(
                message
                    .copy_named_draft(part("copy"), words, copy)
                    .action(discard),
            )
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
    let Some(field) = fields.open.get(&key) else {
        let button = if crate::world::stories::is_story(item) && open.is_empty() {
            let link = index.link_to(at);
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
                    threads.open.entry(key).or_insert(Field::Suggested);
                    threads.focus = Some(key);
                },
            ))
        };
        let add = kit::button::flush_line([button]);
        return Some(column.child(add).into_any_element());
    };
    let words = field.words(index, id)?;
    let name = format!("{name} in {}", threads.as_ref()?.label);
    let discard = if field.draft().is_some() {
        "Discard"
    } else {
        "Cancel"
    };
    let discard = kit::Button::quiet("world-thread-discard", discard)
        .name(format!("{discard} {name}"))
        .on_click(kit::clicked(cx, move |root| {
            root.pages.world.threads.close(key, &name)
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
            let fields = &mut root.pages.world.threads;
            if let Some(field) = fields.open.get_mut(&key) {
                if matches!(field, Field::Suggested) {
                    fields.acts.changed(object(key));
                }
                *field = Field::Edited(words.to_owned());
            }
        }))
        .on_enter(on_key(cx, move |root, _, index, _, _| {
            add(root, index, key)
        }));
    let leave = on_key(cx, move |root, _, _, window, cx| {
        let fields = &mut root.pages.world.threads;
        if fields.open.get(&key).and_then(Field::draft).is_none() {
            fields.open.remove(&key);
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
