//! Keep the DM's original Markdown for actions that change or remove an event.
//! Before the first write the bytes are already in the file. Each successful
//! write captures both sides from the exact inputs to the conditional write.
use super::{
    Book, Event,
    formats::{self, OriginalRow},
};
use std::collections::HashMap;

type Rows = HashMap<String, OriginalRow>;

#[derive(Default)]
pub(super) enum RowUndo {
    #[default]
    Pending,
    Written {
        before: Option<OriginalRow>,
        after: Option<OriginalRow>,
    },
}

impl RowUndo {
    fn saved(&mut self, id: &str, before: &Rows, after: &Rows) -> bool {
        if let Self::Written {
            after: expected, ..
        } = self
        {
            return expected.as_ref() == after.get(id);
        }
        *self = Self::Written {
            before: before.get(id).cloned(),
            after: after.get(id).cloned(),
        };
        true
    }

    pub(super) fn matches(&self, book: &Book, id: &str) -> bool {
        match self {
            Self::Pending => true,
            Self::Written { after, .. } => {
                book.baseline()
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .and_then(|text| formats::original_row(text, id))
                    == *after
            }
        }
    }

    pub(super) fn restore(self, book: &mut Book, id: &str) {
        match self {
            Self::Written {
                before: Some(row), ..
            } => {
                book.restoring.insert(id.to_owned(), row);
            }
            Self::Written {
                before: None,
                after: Some(_),
            } => {
                book.undo_adds.insert(id.to_owned());
            }
            Self::Written {
                before: None,
                after: None,
            }
            | Self::Pending => {}
        }
    }
}

impl Book {
    pub(super) fn clear_restored_rows(&mut self) {
        self.restoring.clear();
        self.undo_adds.clear();
    }

    pub(super) fn rows_written(&mut self, source: Option<&str>, text: &str) {
        let file = self.file();
        let results = &mut self.results;
        if results.acts.is_empty() && results.ruling.is_empty() && results.removal.is_empty() {
            return;
        }
        let before = source.map(formats::original_rows).unwrap_or_default();
        let after = formats::original_rows(text);
        results.acts.source_changed(|act| {
            act.owner.file != file || act.row.saved(&act.owner.id, &before, &after)
        });
        results.ruling.source_changed(|ruling| {
            ruling.file != file || ruling.row.saved(&ruling.after.id, &before, &after)
        });
        results.removal.source_changed(|removal| {
            removal.file != file || removal.row.saved(&removal.event.id, &before, &after)
        });
    }

    pub(super) fn check_undo_rows(&self, source: &str) -> Result<(), String> {
        if self.restoring.is_empty() && self.undo_adds.is_empty() {
            return Ok(());
        }
        // A sync of a different event must not lose the original spelling.
        // A change even to a comment inside the affected row stops this write.
        if let Some(baseline) = self.baseline().filter(|bytes| *bytes != source.as_bytes()) {
            let before = formats::original_rows(
                std::str::from_utf8(baseline).map_err(|error| error.to_string())?,
            );
            let now = formats::original_rows(source);
            if self
                .restoring
                .keys()
                .chain(&self.undo_adds)
                .any(|id| before.get(id) != now.get(id))
            {
                return Err("Timeline.md changed during Undo. Compare it before saving.".into());
            }
        }
        Ok(())
    }

    pub(super) fn patch_events(&self, source: &str, events: &[Event]) -> Result<String, String> {
        formats::patch_with_rows(
            source,
            events,
            &self.session_links,
            self.run_write,
            &self.restoring,
            &self.undo_adds,
        )
    }
}
