use super::{Clock, RuleSource, Trackers};
use crate::timeline::Book;
use splat_campaign::campaign::Campaign;
use splat_content_ui::lookup::ContentIndex;
use std::sync::Arc;
use uuid::Uuid;

pub fn clock(book: &Book) -> Clock<'_> {
    Clock {
        changes: book.changes(),
        conflict: book.conflict(),
        unreadable: book.unreadable(),
        day: book.shape().day_now(),
    }
}

/// The clock at a click: the Timeline follows its file first.
pub fn clock_now(book: &mut Book) -> Clock<'_> {
    book.read_if_changed();
    clock(book)
}

pub fn poll(
    trackers: &mut Trackers,
    index: Option<Arc<ContentIndex>>,
    campaign: Option<&Campaign>,
    played: Option<Uuid>,
    timeline: &Book,
) -> bool {
    let again = trackers.poll(
        index.map(|index| index as Arc<dyn RuleSource>),
        campaign,
        played,
        clock(timeline),
    );
    if timeline.unreadable().is_none() {
        trackers.follow_events(|event| timeline.position(event).is_some());
    }
    again
}
