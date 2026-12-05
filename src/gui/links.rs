//! The campaign's notes as every note editor's link picker reads them (`kit::LinkSource`). Each
//! host of `kit::NoteEditor` gives `note_links(root, cx)`: one source, so the session note, World
//! and Lookup's notes and a DM screen tile find, link and make notes the same way.
//!
//! Rows come from the content index's search (`ContentIndex::search`, an index of words); a link
//! is `ContentIndex::link_to`, the form the Reader's resolver reads back to the same note.
use super::{SplatRoot, kit};
use crate::lookup::ContentIndex;
use crate::world::WorldType;
use gpui::{App, Context, WeakEntity};
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

/// The link source for a note editor drawn in this frame: the index as it is now (an `Arc`, O(1)).
pub(crate) fn note_links(root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::NoteLinks {
    Rc::new(CampaignLinks {
        index: root.app.lookup.index(),
        root: cx.weak_entity(),
    })
}

struct CampaignLinks {
    index: Option<Arc<ContentIndex>>,
    root: WeakEntity<SplatRoot>,
}

/// A note the DM's campaign holds now (a new one, or a saved NPC), by the campaign's one create
/// path (it never writes over a file); the index reads the files again. `make` writes it and
/// gives its link.
fn make(
    root: &mut SplatRoot,
    make: impl FnOnce(&crate::persistence::Campaign, Option<&ContentIndex>) -> Result<String, String>,
) -> Result<String, String> {
    let index = root.app.lookup.index();
    let campaign = root
        .app
        .campaigns
        .active_campaign()
        .ok_or_else(|| "Open a campaign first.".to_owned())?;
    let link = make(&campaign, index.as_deref())?;
    root.app.lookup.refresh();
    root.app.lookup.files_changed = true;
    Ok(link)
}

/// `Create` of a note named `name`: a plain World note, and the link to it.
fn create_note(root: &mut SplatRoot, name: &str) -> Result<String, String> {
    let kind = WorldType::from_words("");
    make(root, |campaign, index| {
        crate::world::create_entry(campaign, name, &kind)?;
        Ok(crate::world::new_entry_link(index, name, &kind))
    })
}

/// The row of the note at `at` of the index: its id, name, and what tells it from another of
/// the same name.
fn note_row(index: &ContentIndex, at: usize) -> Option<kit::PickerRow<Uuid>> {
    let item = index.items.get(at)?;
    // A note of the DM's says where it is: two notes of one name differ by their folder. A
    // book's entry says what it is.
    let detail = if item.is_world_note() || item.is_note() {
        kit::picker::Detail::Path(item.entry.path.clone().into())
    } else {
        kit::picker::Detail::Words(index.result_detail(at).into())
    };
    Some(kit::PickerRow {
        key: item.entry.id,
        words: item.entry.name.clone().into(),
        detail: Some(detail),
    })
}

/// The link to the note `id` that the Reader reads back to it (`ContentIndex::link_to`).
fn note_link(index: &ContentIndex, id: Uuid) -> Option<String> {
    Some(index.link_to(index.position(id)?))
}

impl CampaignLinks {
    fn make_in(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut SplatRoot) -> Result<String, String>,
    ) -> Result<String, String> {
        self.root
            .update(cx, |root, cx| {
                let link = act(root);
                cx.notify();
                link
            })
            .unwrap_or_else(|_| Err("Open a campaign first.".to_owned()))
    }
}

impl kit::LinkSource for CampaignLinks {
    fn revision(&self) -> u64 {
        self.index.as_ref().map_or(0, |index| index.generation())
    }

    fn find(&self, words: &str) -> Vec<usize> {
        self.index
            .as_ref()
            .map_or_else(Vec::new, |index| index.search(words))
    }

    fn row(&self, at: usize) -> Option<kit::PickerRow<Uuid>> {
        note_row(self.index.as_ref()?, at)
    }

    fn place(&self, id: Uuid) -> Option<usize> {
        self.index.as_ref()?.position(id)
    }

    fn link(&self, id: Uuid, shown: Option<&str>) -> Option<String> {
        let link = note_link(self.index.as_ref()?, id)?;
        Some(match shown {
            Some(shown) => with_words(&link, shown),
            None => link,
        })
    }

    fn create(&self, name: &str, cx: &mut App) -> Result<String, String> {
        self.make_in(cx, |root| create_note(root, name))
    }

    fn roll_npc(&self) -> Result<splat_content_ui::npc_generator::Generated, String> {
        let index = self
            .index
            .as_ref()
            .ok_or_else(|| "The campaign’s notes are still loading.".to_owned())?;
        splat_content_ui::npc_generator::roll(&index.npc_tables())
    }

    fn save_npc(
        &self,
        npc: &splat_content_ui::npc_generator::Generated,
        cx: &mut App,
    ) -> Result<String, String> {
        self.make_in(cx, |root| {
            make(root, |campaign, index| {
                crate::world::create_generated(campaign, npc)?;
                Ok(crate::world::new_entry_link(
                    index,
                    &npc.name,
                    &WorldType::NPC,
                ))
            })
        })
    }
}

/// The campaign's notes for a `kit::Picker` (the plan's Scene field): the same index, rows and
/// links as every note editor's link picker.
pub(crate) struct Notes;

impl kit::PickerSource<SplatRoot> for Notes {
    type Key = Uuid;
    type Matches = Vec<usize>;
    type Revision = u64;

    fn revision(&self, root: &SplatRoot) -> u64 {
        root.app
            .lookup
            .index()
            .map_or(0, |index| index.generation())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Vec<usize> {
        match root.app.lookup.index() {
            Some(index) if !words.is_empty() => index.search(words),
            _ => Vec::new(),
        }
    }

    fn count(&self, found: &Vec<usize>) -> usize {
        found.len()
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Vec<usize>,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        let Some(index) = root.app.lookup.index() else {
            return Vec::new();
        };
        found[range.start.min(found.len())..range.end.min(found.len())]
            .iter()
            .filter_map(|&at| note_row(&index, at))
            .collect()
    }

    fn position(&self, root: &SplatRoot, found: &Vec<usize>, id: &Uuid) -> Option<usize> {
        let at = root.app.lookup.index()?.position(*id)?;
        found.iter().position(|&other| other == at)
    }
}

/// The link a pick of `Notes` writes: the chosen note's, or a new note's for `Create`.
pub(crate) fn picked(root: &mut SplatRoot, pick: kit::Pick<Uuid>) -> Result<String, String> {
    match pick {
        kit::Pick::Row(id) => root
            .app
            .lookup
            .index()
            .and_then(|index| note_link(&index, id))
            .ok_or_else(|| "That note is gone from the campaign.".to_owned()),
        kit::Pick::Create(name) => create_note(root, &name),
        kit::Pick::Clear => Err(String::new()),
    }
}

/// `link` (`[[target]]` or `[[target|name]]`) showing `shown` in place of its name: the same
/// target, so it reads back to the same note.
fn with_words(link: &str, shown: &str) -> String {
    let inner = link
        .strip_prefix("[[")
        .and_then(|link| link.strip_suffix("]]"))
        .unwrap_or(link);
    let target = inner.split_once('|').map_or(inner, |(target, _)| target);
    let shown: String = shown
        .trim()
        .chars()
        .filter(|c| !matches!(c, '|' | '[' | ']'))
        .collect();
    if shown == target {
        format!("[[{target}]]")
    } else {
        format!("[[{target}|{shown}]]")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_link_shows_the_selected_words_and_keeps_its_target() {
        assert_eq!(
            super::with_words("[[Bran]]", "the smith"),
            "[[Bran|the smith]]"
        );
        assert_eq!(
            super::with_words("[[NPCs/Bran|Bran]]", "Bran"),
            "[[NPCs/Bran|Bran]]"
        );
        assert_eq!(super::with_words("[[Bran]]", "Bran"), "[[Bran]]");
        assert_eq!(super::with_words("[[Bran]]", "a [b]|c"), "[[Bran|a bc]]");
    }
}
