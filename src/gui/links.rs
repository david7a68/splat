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

impl CampaignLinks {
    /// A note the DM's campaign holds now (a new one, or a saved NPC), by the campaign's one
    /// create path; the index reads it again. `make` writes it and gives its link.
    fn make(
        &self,
        cx: &mut App,
        make: impl FnOnce(&crate::persistence::Campaign, Option<&ContentIndex>) -> Result<String, String>,
    ) -> Result<String, String> {
        let index = self.index.clone();
        self.root
            .update(cx, |root, cx| {
                let campaign = root
                    .app
                    .campaigns
                    .active_campaign()
                    .ok_or_else(|| "Open a campaign first.".to_owned())?;
                let link = make(&campaign, index.as_deref())?;
                root.app.lookup.refresh();
                root.app.lookup.files_changed = true;
                cx.notify();
                Ok(link)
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
        let index = self.index.as_ref()?;
        let item = index.items.get(at)?;
        // A note of the DM's says where it is: two notes of one name differ by their folder.
        // A book's entry says what it is.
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

    fn place(&self, id: Uuid) -> Option<usize> {
        self.index.as_ref()?.position(id)
    }

    fn link(&self, id: Uuid, shown: Option<&str>) -> Option<String> {
        let index = self.index.as_ref()?;
        let link = index.link_to(index.position(id)?);
        Some(match shown {
            Some(shown) => with_words(&link, shown),
            None => link,
        })
    }

    fn create(&self, name: &str, cx: &mut App) -> Result<String, String> {
        let kind = WorldType::from_words("");
        self.make(cx, |campaign, index| {
            crate::world::create_entry(campaign, name, &kind)?;
            Ok(crate::world::new_entry_link(index, name, &kind))
        })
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
        self.make(cx, |campaign, index| {
            crate::world::create_generated(campaign, npc)?;
            Ok(crate::world::new_entry_link(
                index,
                &npc.name,
                &WorldType::NPC,
            ))
        })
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
        assert_eq!(super::with_words("[[Bran]]", "the smith"), "[[Bran|the smith]]");
        assert_eq!(
            super::with_words("[[NPCs/Bran|Bran]]", "Bran"),
            "[[NPCs/Bran|Bran]]"
        );
        assert_eq!(super::with_words("[[Bran]]", "Bran"), "[[Bran]]");
        assert_eq!(super::with_words("[[Bran]]", "a [b]|c"), "[[Bran|a bc]]");
    }
}
