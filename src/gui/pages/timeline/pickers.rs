//! The Timeline's pickers' sources: the sessions (Session of this event, Show one session,
//! Session for new events) and the events (Place after). Each reads a list the page made once
//! for each change of what it lists (`TimelinePage::follow_choices`): a search reads its name
//! index, and a picker asks for the rows in view only.
use crate::gui::{SplatRoot, kit};
use crate::timeline::choices::{ChoiceDetail, ChoiceRow, Found};
use uuid::Uuid;

/// A list's row, as a picker draws it.
fn picker_row<K>(row: ChoiceRow<K>) -> kit::PickerRow<K> {
    kit::PickerRow {
        key: row.key,
        words: row.words.into(),
        detail: row.detail.map(|detail| match detail {
            ChoiceDetail::File(file) => kit::picker::Detail::Path(file.into()),
            ChoiceDetail::Place(place) => {
                kit::picker::Detail::Words(format!("Event {place}").into())
            }
        }),
    }
}

/// The campaign's sessions.
pub(super) struct Sessions;

impl kit::PickerSource<SplatRoot> for Sessions {
    type Key = Uuid;
    type Matches = Found;
    type Revision = Option<u64>;

    fn revision(&self, root: &SplatRoot) -> Option<u64> {
        root.app.timeline_page.session_choices_of
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Found {
        root.app.timeline_page.session_choices.find(words, None)
    }

    fn count(&self, found: &Found) -> usize {
        found.len()
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Found,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        let list = &root.app.timeline_page.session_choices;
        list.rows(found, range)
            .into_iter()
            .map(picker_row)
            .collect()
    }

    fn position(&self, root: &SplatRoot, found: &Found, id: &Uuid) -> Option<usize> {
        root.app.timeline_page.session_choices.position(found, id)
    }
}

/// The words of session `id` in the list, if it is there.
pub(super) fn session_words(root: &SplatRoot, id: Uuid) -> Option<String> {
    let list = &root.app.timeline_page.session_choices;
    list.get(&id).map(|row| row.words.clone())
}

/// Every event but the open one (its own id), for its Place after.
pub(super) struct PlaceAfter(pub String);

impl kit::PickerSource<SplatRoot> for PlaceAfter {
    type Key = String;
    type Matches = Found;
    type Revision = Option<(crate::design::memo::Revision, u64)>;

    fn revision(&self, root: &SplatRoot) -> Self::Revision {
        root.app.timeline_page.event_choices_of
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Found {
        let list = &root.app.timeline_page.event_choices;
        list.find(words, Some(&self.0))
    }

    fn count(&self, found: &Found) -> usize {
        found.len()
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Found,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<String>> {
        let list = &root.app.timeline_page.event_choices;
        list.rows(found, range)
            .into_iter()
            .map(picker_row)
            .collect()
    }

    fn position(&self, root: &SplatRoot, found: &Found, id: &String) -> Option<usize> {
        root.app.timeline_page.event_choices.position(found, id)
    }
}

/// The words of event `id` in Place after's list, if it is there.
pub(super) fn event_words(root: &SplatRoot, id: &str) -> Option<String> {
    let list = &root.app.timeline_page.event_choices;
    list.get(&id.to_owned()).map(|row| row.words.clone())
}
