//! What the forms of the run settings and the combat folders say.

use super::*;
use crate::design::acts::Act;
use splat_encounters_ui::encounters::Note;

/// What is wrong with a form, each with its choices.
pub(crate) fn notes(id: &str, notes: Vec<Note>, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let line = |(at, note): (usize, Note)| {
        let mut message = kit::Message::new(note.tone, note.words);
        for (label, act) in note.choices {
            let button = kit::Button::secondary(name_id(format!("{id}-{at}-{label}")), label)
                .density(crate::gui::theme::Density::Read)
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.app.encounters.note_act(act);
                }));
            message = message.action(button);
        }
        let file = note.file.map(kit::OpenFile::Edit);
        let file = file.map(|file| file.link(name_id(format!("{id}-{at}-file"))));
        file.into_iter()
            .fold(message, kit::Message::action)
            .into_any_element()
    };
    notes.into_iter().enumerate().map(line).collect()
}

/// The results of a settings form.
pub(crate) fn acts<'a>(
    id: &'static str,
    scope: &kit::UndoScope,
    shown: impl IntoIterator<Item = &'a Act<Encounters>>,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::acts(
        id,
        scope,
        shown,
        cx,
        |root| &mut root.app.encounters,
        Encounters::settings_acts,
    )
}
