use super::Book;

#[derive(Clone, Copy)]
pub enum TestUndo {
    Remove,
    Reload,
    Ruling,
    Placed,
}

pub fn press_footer_undo(book: &mut Book, which: TestUndo) -> Option<String> {
    use crate::design::outcome::{Messages, PaneFrame, Said, UndoStep, Verb};
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    let file = book.file();
    let words = crate::sentence!("A result.");
    let step = match which {
        TestUndo::Remove => UndoStep::verb(Verb::Remove),
        TestUndo::Reload => UndoStep::verb(Verb::Reload),
        TestUndo::Ruling => UndoStep::of(Verb::Change, "ruling"),
        TestUndo::Placed => UndoStep::of(Verb::Move, "event"),
    };
    macro_rules! line {
        ($shown:expr) => {
            $shown.map(|shown| {
                shown.outcome(&frame, |_| {
                    Said::new(words).undo(step.pressed_as(())).into()
                })
            })
        };
    }
    let kept = match which {
        TestUndo::Remove => line!(
            book.results
                .acts
                .newest_first(&file.0)
                .find(|shown| shown.value().removal().is_some())
        ),
        TestUndo::Reload => line!(book.results.reloaded.get(&file)),
        TestUndo::Ruling => line!(
            book.results
                .acts
                .newest_first(&file.0)
                .find(|shown| shown.value().is_ruling())
        ),
        TestUndo::Placed => line!(book.placed_shown().next()),
    };
    if let Some(kept) = kept {
        messages.kept(kept);
    }
    let ticket = messages
        .into_plain()
        .iter()
        .find_map(|line| line.press_undo())
        .and_then(|press| press.ticket)?;
    match which {
        TestUndo::Reload => {
            book.undo_reload(ticket);
            None
        }
        TestUndo::Ruling => book.undo(&ticket).and(None),
        TestUndo::Remove | TestUndo::Placed => book.undo(&ticket),
    }
}
