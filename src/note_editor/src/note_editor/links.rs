//! Links under the selection and pasting a link copied from a note.
use super::projection::Projection;
use pulldown_cmark::LinkType;
use std::ops::Range;

impl super::NoteModel {
    pub(super) fn paste_copied_link(&mut self, markdown: &str) -> Option<super::history::Edit> {
        let selected = self.view()?.selection.range();
        if selected.is_empty() || markdown.contains(['\n', '\r']) {
            return None;
        }
        let map = self.projection()?;
        let link = map.pairs().iter().find(|pair| {
            pair.link.is_some()
                && map.shown(pair.inner.start) == map.shown(selected.start)
                && map.shown(pair.inner.end) == map.shown(selected.end)
        })?;
        let start = self.seat()?.start().get();
        let range = start + link.outer.start..start + link.outer.end;
        let old = &self.source()[range.clone()];
        if old.starts_with('!') || old == markdown {
            return None;
        }
        let markdown = if self.active_cell().is_some() {
            super::table::escape_pipes("", markdown, |_| {})
        } else {
            markdown.into()
        };
        let mut candidate = self.source().to_owned();
        candidate.replace_range(range.clone(), &markdown);
        let inserted = range.start..range.start + markdown.len();
        if !Projection::in_note(&candidate, inserted)
            .pairs()
            .iter()
            .any(|pair| pair.link.is_some() && pair.outer == (0..markdown.len()))
        {
            return None;
        }
        self.pick(range, &markdown, super::history::LinkEdit::Insert)
    }

    pub fn link_around(&self, range: Range<usize>) -> Option<(Range<usize>, Range<usize>)> {
        let at = range.start;
        let seat = match self.link_context(at)? {
            super::LinkContext::Prose => self.press_text(self.byte(at)),
            super::LinkContext::Table => {
                let table = self.table_at(at)?;
                table.words(table.at(at)?)?
            }
        };
        let start = seat.start;
        let at = at.checked_sub(start)?;
        let end = range.end.saturating_sub(start).max(at.saturating_add(1));
        Projection::in_note(self.source(), seat)
            .pairs()
            .iter()
            .find(|pair| {
                pair.outer.start < end
                    && at < pair.outer.end
                    && !matches!(pair.link, None | Some(LinkType::Autolink | LinkType::Email))
            })
            .map(|pair| {
                (
                    start + pair.outer.start..start + pair.outer.end,
                    start + pair.inner.start..start + pair.inner.end,
                )
            })
    }
}
