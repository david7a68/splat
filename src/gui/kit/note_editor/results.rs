//! The window shows additions. The note keeps a refusal or an NPC that waits.
use super::field;
use super::link_source::{MadeFile, MadeKind, NpcAction};
use super::links::{Links, Written};
use super::state::{Ed, NoteState, edit};
use crate::design::ResultOrder;
use crate::gui::kit::{self, Button, IconButton, Message, Tone};
use crate::gui::theme::{Density, S, XS};
use crate::world::UnmakeError;
use gpui::{AnyElement, App, ElementId, Entity, Window, prelude::*};
use splat_content_ui::note_editor::history::{InsertedLink, LinkEdit, Snapshot};
use std::cell::Cell;
use std::rc::Rc;

pub(super) struct Added {
    id: ResultOrder,
    file: MadeFile,
    section: Option<String>,
    /// The link that Undo takes out. `None`: Undo ended.
    written: Option<Rc<InsertedLink>>,
    said: Option<String>,
}

impl Added {
    fn end(&mut self, why: String) {
        self.written = None;
        self.said = Some(why);
    }

    /// Ctrl+Z took the file away from another place.
    fn taken(&self) -> bool {
        let step = self.file.step.as_ref();
        step.is_some_and(|step| step.taken.get())
    }

    fn words_changed(&self, kept: bool) -> String {
        self.file.kind.words_changed(&self.file.name, kept)
    }
}

impl Links {
    pub(super) fn follow(&mut self, now: &Snapshot) {
        self.added.retain(|added| !added.taken());
        for added in &mut self.added {
            if added.written.as_ref().is_some_and(|link| !link.follow(now)) {
                added.end(added.words_changed(true));
            }
        }
    }

    pub(super) fn add(
        &mut self,
        file: MadeFile,
        section: Option<String>,
        written: Written,
        cx: &mut App,
    ) {
        let link = Rc::new(InsertedLink::new(
            written.base,
            written.range.start,
            written.link,
            written.replaced,
        ));
        if let Some(step) = &file.step {
            (step.keep)(link.clone(), cx);
        }
        self.added.retain(|added| added.written.is_some());
        self.added.push(Added {
            id: ResultOrder::issue(),
            file,
            section,
            written: Some(link),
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
    fn unmake(&mut self, id: ResultOrder) {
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
                let taken = link.is_some_and(|link| {
                    let Some(range) = link.range() else {
                        self.edited(Some(link.end_redo()));
                        self.flush();
                        return true;
                    };
                    self.write_exact(range, &link.replaced, LinkEdit::UndoFile)
                        .is_some()
                });
                if taken {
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
            !link.restored()
                && self.cache == Some(link.base())
                && match link.range() {
                    Some(range) => {
                        model.source().get(range.clone()) == Some(link.link.as_str())
                            && model.can_pick(&range)
                    }
                    None => !model.source().contains(link.link.trim()),
                }
        });
        let changed = || UnmakeError::Ended(added.words_changed(true));
        let (link, links) = written
            .zip(self.picker.source.as_ref())
            .ok_or_else(changed)?;
        links.check_host(link.base(), link.link.trim_start(), self.cx)?;
        (added.file.unmake)(self.cx)
    }
}

pub(super) fn made_lines(
    state: &Entity<NoteState>,
    id: &ElementId,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let editor = state.read(cx);
    let picker = &editor.picker;
    let source = picker.source.as_ref()?;
    let child = |part: String| ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.into());
    let undo = |part: String, label: String| {
        Button::quiet(child(part), "Undo")
            .name(label.clone())
            .hint(label)
            .density(Density::Read)
    };
    let hide = |hidden: Rc<Cell<bool>>| {
        let hides = move |_: &mut NoteState| hidden.set(true);
        let hide = close(state, child("npc-hide".into()), "Hide NPC reminder", hides);
        hide.hint("Hide this reminder. Type / to show it again.")
    };
    let mut lines = Vec::new();
    if let Some((held, roll, order)) = source.discarded_npc() {
        kit::results::addition(window, cx, order, || {
            let name = Some(roll.npc.name.trim()).filter(|name| !name.is_empty());
            let name = name.unwrap_or("NPC");
            let undoes = state.clone();
            let act = move |window: &mut Window, cx: &mut App| {
                edit(&undoes, window, cx, |ed| {
                    let links = ed.picker.source.as_ref();
                    let card =
                        links.and_then(|links| links.npc_action(NpcAction::UndoDiscard(held)));
                    if let Some(card) = card {
                        ed.resume_npc(card);
                    }
                });
            };
            let label = format!("Undo discard of {name}");
            let button = undo("npc-undo-discard".into(), label);
            Message::new(Tone::Info, format!("Discarded the draft of “{name}”."))
                .action(kit::undo_button(button, act))
        });
    }
    let held = source.held_npc().filter(|_| !picker.open.is_some());
    if let Some(card) = held.filter(|card| !card.hidden.get()) {
        let (model, resumes, hidden) = (&editor.model, state.clone(), card.hidden.clone());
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
        let row = kit::h_flex().gap(S).child(resume).child(hide(hidden));
        lines.push(row.into_any_element());
    }
    if let Some(refused) = &picker.refused {
        let dismiss = close(state, child("attach-dismiss".into()), "Dismiss", |state| {
            state.picker.refused = None;
        });
        let message = Message::new(Tone::Warning, refused.clone()).small();
        lines.push(message.dismiss(dismiss).into_any_element());
    }
    let mut shown = std::collections::HashSet::new();
    let mut addition = |added: &Added| {
        let (id, state, kind) = (added.id, state.clone(), &added.file.kind);
        let here = added.written.as_deref().and_then(InsertedLink::range);
        let mut message = match &added.said {
            Some(why) => Message::new(Tone::Warning, why.clone()),
            None if here.is_none() => Message::new(Tone::Info, kind.kept(&added.file.name)),
            None => Message::new(Tone::Success, kind.done(&added.file.name)),
        }
        .small();
        if added.written.is_none() {
            if let MadeKind::Image { path, .. } = kind
                && let Some(url) = path.parent().and_then(crate::gui::kit::file::file_url)
                && shown.insert(url.clone())
            {
                let show = Button::quiet(child(format!("made-files-{id:?}")), "Show files");
                let show = show.density(Density::Read).hint(path.display().to_string());
                message = message.action(show.on_click(move |_, _, cx| cx.open_url(&url)));
            }
            let dismiss = child(format!("made-dismiss-{id:?}"));
            return message.dismiss(close(&state, dismiss, "Dismiss", move |state| {
                state.picker.added.retain(|added| added.id != id);
            }));
        }
        if let Some(section) = added.section.as_ref().filter(|_| here.is_some()) {
            let editor = state.clone();
            let label = format!("Open to check #{section}");
            let check = Button::quiet(child(format!("check-section-{id:?}")), label);
            let check = check.density(Density::Read).on_click(move |_, window, cx| {
                edit(&editor, window, cx, |ed| {
                    let mut added = ed.picker.added.iter();
                    let added = added.find(|added| added.id == id);
                    let written = added.and_then(|added| added.written.as_deref());
                    if let Some(range) = written.and_then(InsertedLink::range)
                        && let Some(target) = ed.source_link(range.end.saturating_sub(1), ed.cx)
                    {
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
        let button = undo(format!("made-undo-{id:?}"), label);
        message.action(kit::undo_button(button, act))
    };
    for added in picker.added.iter().rev().filter(|added| !added.taken()) {
        if added.said.is_some() {
            lines.push(addition(added).into_any_element());
        } else {
            kit::results::addition(window, cx, added.id, || addition(added));
        }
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
