//! The lines under a note: what its links added, with Undo, and an NPC that waits.
use super::field;
use super::link_source::{MadeFile, MadeKind, NpcAction};
use super::links::{Links, Written};
use super::state::{Ed, NoteState, edit};
use crate::gui::kit::{self, Button, IconButton, Message, Tone};
use crate::gui::theme::{Density, S, XS};
use crate::world::UnmakeError;
use gpui::{AnyElement, App, ElementId, Entity, Window, prelude::*};
use splat_content_ui::note_editor::history::{LinkEdit, Snapshot};

pub(super) struct Added {
    id: uuid::Uuid,
    file: MadeFile,
    section: Option<String>,
    /// The link that Undo takes out. `None`: Undo ended.
    written: Option<Written>,
    said: Option<String>,
}

impl Added {
    fn end(&mut self, why: String) {
        self.written = None;
        self.said = Some(why);
    }

    fn words_changed(&self, kept: bool) -> String {
        self.file.kind.words_changed(&self.file.name, kept)
    }
}

impl Written {
    /// Follows the note's changes. `false`: the link's own words changed.
    fn follow(&mut self, now: &Snapshot) -> bool {
        let Some(writes) = now.since(self.base) else {
            return false;
        };
        for change in writes.iter().flat_map(|write| write.changes.iter()) {
            self.range = change.covering(self.range.clone());
        }
        self.base = now.revision;
        now.words.get(self.range.clone()) == Some(self.link.as_str())
    }
}

impl Links {
    pub(super) fn follow(&mut self, now: &Snapshot) {
        for added in &mut self.added {
            if added.written.as_mut().is_some_and(|link| !link.follow(now)) {
                added.end(added.words_changed(true));
            }
        }
    }

    pub(super) fn add(&mut self, file: MadeFile, section: Option<String>, written: Written) {
        self.added.retain(|added| added.written.is_some());
        self.added.push(Added {
            id: crate::hermetic::new_uuid(),
            file,
            section,
            written: Some(written),
            said: None,
        });
    }

    pub(super) fn has_results(&self) -> bool {
        let source = self.source.as_ref();
        !self.added.is_empty()
            || self.refused.is_some()
            || source.is_some_and(|links| links.discarded_npc().is_some())
    }
}

impl Ed<'_, '_> {
    fn unmake(&mut self, id: uuid::Uuid) {
        self.cx.notify();
        let Some(at) = self.picker.added.iter().position(|added| added.id == id) else {
            return;
        };
        let mut added = self.picker.added.remove(at);
        match self.remove_file(&added) {
            Err(UnmakeError::Retry(why)) => added.said = Some(why),
            Err(UnmakeError::Ended(why)) => added.end(why),
            Ok(()) => {
                let link = added.written.take();
                let taken = link.and_then(|link| {
                    self.write_exact(link.range, &link.replaced, LinkEdit::UndoFile)
                });
                if taken.is_some() {
                    return;
                }
                added.end(added.words_changed(false));
            }
        }
        self.picker.added.insert(at, added);
    }

    fn remove_file(&mut self, added: &Added) -> Result<(), UnmakeError> {
        let model = &self.model;
        let written = added.written.as_ref().filter(|link| {
            self.cache == Some(link.base)
                && model.source().get(link.range.clone()) == Some(link.link.as_str())
                && model.can_pick(&link.range)
        });
        let changed = || UnmakeError::Ended(added.words_changed(true));
        let (link, links) = written
            .zip(self.picker.source.as_ref())
            .ok_or_else(changed)?;
        links.check_host(link.base, link.link.trim_start(), self.cx)?;
        (added.file.unmake)(self.cx)
    }
}

pub(super) fn made_lines(
    state: &Entity<NoteState>,
    id: &ElementId,
    cx: &App,
) -> Option<AnyElement> {
    let editor = state.read(cx);
    let picker = &editor.picker;
    let source = picker.source.as_ref()?;
    let scope = kit::UndoScope::new(id.clone());
    let child = |part: String| ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.into());
    type Act = Box<dyn Fn(&mut Window, &mut App)>;
    let undo = |part: String, label: String, act: Act| {
        let button = Button::quiet(child(part), label).density(Density::Read);
        kit::Undo::new(&scope, None, button, act)
    };
    let hide = |held: uuid::Uuid| {
        let hides = move |state: &mut NoteState| state.picker.hidden_npc = Some(held);
        let hide = close(state, child("npc-hide".into()), "Hide NPC reminder", hides);
        hide.hint("Hide this reminder. Type / to show it again.")
    };
    let mut lines = Vec::new();
    let discarded = source.discarded_npc();
    if let Some((held, npc)) = discarded.filter(|(held, _)| picker.hidden_npc != Some(*held)) {
        let name = Some(npc.name.trim()).filter(|name| !name.is_empty());
        let name = name.unwrap_or("NPC");
        let undoes = state.clone();
        let act = move |window: &mut Window, cx: &mut App| {
            edit(&undoes, window, cx, |ed| {
                let links = ed.picker.source.as_ref();
                let card = links.and_then(|links| links.npc_action(NpcAction::UndoDiscard(held)));
                if let Some(card) = card {
                    ed.resume_npc(card);
                }
            });
        };
        let label = format!("Undo discard of {name}");
        lines.push(
            Message::new(Tone::Info, format!("Discarded the draft of “{name}”."))
                .action(undo("npc-undo-discard".into(), label, Box::new(act)))
                .dismiss(hide(held))
                .into_any_element(),
        );
    }
    let held = source.held_npc().filter(|_| !picker.open.is_some());
    if let Some(card) = held.filter(|card| picker.hidden_npc != Some(card.id)) {
        let (model, resumes, held) = (&editor.model, state.clone(), card.id);
        let caret = model
            .selection()
            .map_or(model.window().start(), |now| now.head);
        let fits = || {
            #[cfg(test)]
            super::tests::count_read();
            let fits = model.link_context_for(&(caret.get()..caret.get()));
            model.stamp((caret, fits.is_some()))
        };
        let kept = picker.fits.get();
        let kept = kept.filter(|kept| model.read(kept).is_some_and(|fits| fits.0 == caret));
        let kept = kept.unwrap_or_else(fits);
        picker.fits.set(Some(kept));
        let fits = model.read(&kept).is_some_and(|fits| fits.1);
        let blocked = "Move the caret to a place that can hold a link.";
        let resume = Button::quiet(child("npc-resume".into()), "Resume NPC")
            .key("/gen then Enter")
            .blocked((!fits).then_some(blocked))
            .on_click(move |_, window, cx| {
                edit(&resumes, window, cx, |ed| ed.resume_npc(card.clone()));
            });
        let row = kit::h_flex().gap(S).child(resume).child(hide(held));
        lines.push(row.into_any_element());
    }
    if let Some(refused) = &picker.refused {
        let dismiss = close(state, child("attach-dismiss".into()), "Dismiss", |state| {
            state.picker.refused = None;
        });
        let message = Message::new(Tone::Warning, refused.clone()).small();
        lines.push(message.dismiss(dismiss).into_any_element());
    }
    let addition = |added: &Added| {
        let (id, state, kind) = (added.id, state.clone(), &added.file.kind);
        let mut message = match &added.said {
            Some(why) => Message::new(Tone::Warning, why.clone()),
            None => Message::new(Tone::Success, kind.done(&added.file.name)),
        }
        .small();
        if added.written.is_none() {
            if let MadeKind::Image { path, .. } = kind
                && let Some(url) = path.parent().and_then(crate::design::outcome::file_url)
            {
                let show = Button::quiet(child(format!("made-files-{id}")), "Show files");
                let show = show.density(Density::Read).hint(path.display().to_string());
                message = message.action(show.on_click(move |_, _, cx| cx.open_url(&url)));
            }
            let dismiss = child(format!("made-dismiss-{id}"));
            return message.dismiss(close(&state, dismiss, "Dismiss", move |state| {
                state.picker.added.retain(|added| added.id != id);
            }));
        }
        if let Some(section) = &added.section {
            let editor = state.clone();
            let label = format!("Open to check #{section}");
            let check = Button::quiet(child(format!("check-section-{id}")), label);
            let check = check.density(Density::Read).on_click(move |_, window, cx| {
                edit(&editor, window, cx, |ed| {
                    let mut added = ed.picker.added.iter();
                    let added = added.find(|added| added.id == id);
                    let written = added.and_then(|added| added.written.as_ref());
                    let end = written.map_or(0, |written| written.range.end);
                    if let Some(target) = ed.source_link(end.saturating_sub(1), ed.cx) {
                        field::follow_link(target, &ed.s.host.links, ed.window, ed.cx);
                    }
                });
            });
            message = message.action(check);
        }
        let act = move |window: &mut Window, cx: &mut App| {
            edit(&state, window, cx, |ed| ed.unmake(id));
        };
        let label = format!("Undo add “{}”", added.file.name);
        message.action(undo(format!("made-undo-{id}"), label, Box::new(act)))
    };
    if let Some((latest, earlier)) = picker.added.split_last() {
        if !earlier.is_empty() {
            let title = format!("Earlier additions ({})", earlier.len());
            let earlier = kit::QuietSection::new(child("earlier".into()), title)
                .children(earlier.iter().map(&addition));
            lines.push(earlier.into_any_element());
        }
        lines.push(addition(latest).into_any_element());
    }
    let column = kit::v_flex().gap(S).pl(XS);
    (!lines.is_empty()).then(|| column.children(lines).into_any_element())
}

fn close(
    state: &Entity<NoteState>,
    id: ElementId,
    label: &'static str,
    act: impl Fn(&mut NoteState) + 'static,
) -> IconButton {
    let state = state.clone();
    IconButton::new(id, crate::gui::icons::CLOSE, label).on_click(move |_, _, cx| {
        state.update(cx, |state, cx| {
            act(state);
            cx.notify();
        });
    })
}
