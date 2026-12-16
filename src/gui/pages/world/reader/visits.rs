//! A reader's place follows a visit. Keep the two most recent editors, plus
//! any with a result of their own. For older visits keep the selection on its
//! shared words, without the input, layout, subscriptions or an old index.
use crate::gui::kit;
use gpui::{App, Window};
use splat_content_ui::note_editor::history::Snapshot;

pub(in crate::gui::pages) struct Visits<K> {
    entries: Vec<(K, Visit)>,
}

enum Visit {
    Editor(kit::NoteHandle),
    Selection(kit::NoteRead),
}

impl<K> Default for Visits<K> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<K: Eq> Visits<K> {
    pub(super) fn current(&self) -> Option<(&K, &kit::NoteHandle)> {
        match self.entries.last()? {
            (key, Visit::Editor(handle)) => Some((key, handle)),
            _ => None,
        }
    }

    pub(in crate::gui::pages) fn open(
        &mut self,
        key: K,
        now: &Snapshot,
        window: &mut Window,
        cx: &mut App,
    ) -> kit::NoteHandle {
        if let Some((_, handle)) = self.current().filter(|(at, _)| **at == key) {
            return handle.clone();
        }
        let previous = self
            .entries
            .iter()
            .position(|(at, _)| *at == key)
            .map(|at| self.entries.remove(at).1);
        let handle = match previous {
            Some(Visit::Editor(handle)) => handle,
            saved => {
                let handle = kit::NoteHandle::new("", window, cx);
                if let Some(Visit::Selection(read)) = saved {
                    restore(&handle, read, now, window, cx);
                }
                handle
            }
        };
        self.entries.push((key, Visit::Editor(handle.clone())));
        let count = self.entries.len();
        if count >= 3 {
            let older = &mut self.entries[count - 3].1;
            if let Visit::Editor(note) = older
                && !note.has_results(window, cx)
            {
                if note.at_rest(cx) {
                    self.entries.remove(count - 3);
                } else {
                    *older = Visit::Selection(note.read(cx));
                }
            }
        }
        if self.entries.len() > crate::places::KEPT + 1 {
            self.entries.remove(0);
        }
        handle
    }
}

fn restore(
    handle: &kit::NoteHandle,
    read: kit::NoteRead,
    now: &Snapshot,
    window: &mut Window,
    cx: &mut App,
) {
    let mut selection = read.selection;
    if let Some(changes) = read.revision.and_then(|revision| now.since(revision)) {
        for write in changes {
            for change in write.changes.iter() {
                selection = change.covering(selection);
            }
        }
    } else if read.words.as_ref() != now.words.as_ref() {
        // The note was replaced or reloaded. Never select a stranger's words.
        return;
    }
    handle.follow(now, window, cx);
    handle.select_with_direction(selection, read.reversed, window, cx);
}
