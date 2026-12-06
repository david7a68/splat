//! The campaign's notes as every note editor's link picker reads them (`kit::LinkSource`). Each
//! host of `kit::NoteEditor` gives `note_links(root, cx)`: one source, so the session note, World
//! and Lookup's notes and a DM screen tile find, link and make notes the same way.
//!
//! Rows come from the content index's search (`ContentIndex::search_best`: the best few and a
//! count); a row is a FILE (`kit::NoteKey`); a link is written by `written_link`, which reads it
//! back as the Reader does and says when only Splat can read it.
use super::{SplatRoot, kit};
use crate::lookup::{ContentIndex, card::Destination};
use crate::world::WorldType;
use gpui::{App, Context, WeakEntity};
use kit::{Made, NewNote, NoteKey, NoteLink};
use splat_content_ui::note_editor::LinkContext;
use std::rc::Rc;
use std::sync::{Arc, Weak};

/// The link source for a note editor drawn in this frame. It keeps the index weakly: an editor
/// kept for a session that is not on screen holds no old index alive; the next frame that draws
/// it gives the index then.
pub(crate) fn note_links(root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::NoteLinks {
    Rc::new(campaign_links(root, cx))
}

fn campaign_links(root: &SplatRoot, cx: &Context<SplatRoot>) -> CampaignLinks {
    let index = root.app.lookup.index();
    CampaignLinks {
        generation: index.as_ref().map_or(0, |index| index.generation()),
        index: index.as_ref().map_or_else(Weak::new, Arc::downgrade),
        root: cx.weak_entity(),
    }
}

struct CampaignLinks {
    index: Weak<ContentIndex>,
    generation: u64,
    root: WeakEntity<SplatRoot>,
}

/// The planned note's link: a bare name when the name is the file's and names nothing else, else
/// its path and its name. A planned file is in no index yet, so the name is checked against the
/// index as it is.
fn planned_link(index: Option<&ContentIndex>, relative: &str, name: &str) -> String {
    let name = name.trim();
    let target = relative.strip_suffix(".md").unwrap_or(relative);
    let stem = target.rsplit('/').next().unwrap_or(target);
    let free = index.is_none_or(|index| {
        !index.has_file_named(stem)
            && matches!(index.note_link(name, None), Destination::Nothing { .. })
    });
    if stem == name && free {
        format!("[[{name}]]")
    } else {
        let shown: String = name
            .chars()
            .filter(|c| !matches!(c, '|' | '[' | ']'))
            .collect();
        format!("[[{target}|{shown}]]")
    }
}

/// A note planned in the active campaign: where it would go, and its link.
fn plan(root: &SplatRoot, made: Made, context: LinkContext) -> Result<NewNote, String> {
    let campaign = root
        .app
        .campaigns
        .active_campaign()
        .ok_or_else(|| "Open a campaign first.".to_owned())?;
    let (name, kind) = match &made {
        Made::Note(name) => (name.clone(), WorldType::from_words("")),
        Made::Npc(npc) => (npc.name.clone(), WorldType::NPC),
    };
    let relative = crate::world::planned_entry(&campaign, &name, &kind)?;
    let index = root.app.lookup.index();
    let link = for_context(&planned_link(index.as_deref(), &relative, &name), context);
    Ok(NewNote { made, link })
}

/// Make the planned note by the campaign's one create path (it never writes over a file); the
/// index reads the files again.
fn make(root: &mut SplatRoot, new: &NewNote) -> Result<(), String> {
    let campaign = root
        .app
        .campaigns
        .active_campaign()
        .ok_or_else(|| "Open a campaign first.".to_owned())?;
    match &new.made {
        Made::Note(name) => {
            crate::world::create_entry(&campaign, name, &WorldType::from_words(""))?;
        }
        Made::Npc(npc) => {
            crate::world::create_generated(&campaign, npc)?;
        }
    }
    root.app.lookup.refresh();
    root.app.lookup.files_changed = true;
    Ok(())
}

/// The row of the item at `at`: its file, name, and what tells it from another of the same name.
/// A note of the DM's says where it is (two notes of one name differ by their path); a book's
/// entry says what it is. A row whose link only Splat reads says so before the pick.
fn note_row(index: &ContentIndex, at: usize) -> Option<kit::PickerRow<NoteKey>> {
    let item = index.items.get(at)?;
    let splat_only = matches!(
        written_link(index, at, None, LinkContext::Prose),
        NoteLink::SplatOnly(_)
    );
    let detail = match (item.is_campaign_note(), splat_only) {
        (true, false) => kit::picker::Detail::Path(item.entry.path.clone().into()),
        (true, true) => {
            kit::picker::Detail::Words(format!("Splat only · {}", item.entry.path).into())
        }
        // A book's entry: what it is (no fault scan of the campaign on the typing path).
        (false, _) => kit::picker::Detail::Words(
            format!("Splat only · {}", item.result_detail_marked(None)).into(),
        ),
    };
    Some(kit::PickerRow {
        key: NoteKey {
            id: item.entry.id,
            path: item.entry.path.clone().into(),
        },
        words: item.entry.name.clone().into(),
        detail: Some(detail),
    })
}

/// A link's target and shown words, as the Reader's parse reads it: `None` when the words are
/// not one wiki link.
fn parsed(link: &str) -> Option<(String, String)> {
    use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
    let mut events = splat_content_ui::note_editor::parse(link).map(|(event, _)| event);
    let target = match events.next() {
        Some(Event::Start(Tag::Paragraph)) => match events.next()? {
            Event::Start(Tag::Link {
                link_type: LinkType::WikiLink { .. },
                dest_url,
                ..
            }) => dest_url.into_string(),
            _ => return None,
        },
        _ => return None,
    };
    let mut shown = String::new();
    for event in events.by_ref() {
        match event {
            Event::Text(text) => shown.push_str(&text),
            Event::End(TagEnd::Link) => break,
            _ => return None,
        }
    }
    matches!(events.next(), Some(Event::End(TagEnd::Paragraph)))
        .then_some(())
        .and(events.next().is_none().then_some((target, shown)))
}

/// `link` as written in `context`: in a table its `|` is written `\|`, or it would cut the cell.
fn for_context(link: &str, context: LinkContext) -> String {
    match context {
        LinkContext::Prose => link.to_owned(),
        LinkContext::Table => link.replace('|', "\\|"),
    }
}

/// The link to the item at `at`, showing `shown` (else as `ContentIndex::link_to` shows it), as
/// written in `context`. Read back as the Reader reads it, the link names that item with those
/// words; when its name or path cannot (two files one name can make sure of, `]]` in a file
/// name), the link names the item's id. It is a vault link when the item is a file of the
/// campaign named by its name or path; a book's entry or a link by id only Splat reads.
/// Whether a link's target leads to the note at `at`, its file and no other, by the rule every
/// link host follows (`ContentIndex::note_link`, the card's and the press's `Destination`).
fn leads_to(index: &ContentIndex, target: &str, at: usize) -> bool {
    let entry = &index.items[at].entry;
    matches!(
        index.note_link(target, None),
        Destination::Object { id, path, .. } if id == entry.id && path == entry.path
    )
}

fn written_link(
    index: &ContentIndex,
    at: usize,
    shown: Option<&str>,
    context: LinkContext,
) -> NoteLink {
    let item = &index.items[at];
    let note = index.entry_of(at);
    let base = index.link_to(at);
    let inner = base
        .strip_prefix("[[")
        .and_then(|link| link.strip_suffix("]]"))
        .unwrap_or(&base);
    let (target, given) = inner.split_once('|').unwrap_or((inner, inner));
    let shown = shown.unwrap_or(given);
    let link = if shown == target {
        format!("[[{target}]]")
    } else {
        format!("[[{target}|{shown}]]")
    };
    let reads_back =
        parsed(&link).is_some_and(|(found, words)| words == shown && leads_to(index, &found, note));
    let by_id = target.parse::<uuid::Uuid>().is_ok();
    match (reads_back, item.is_campaign_note() && !by_id) {
        (true, true) => NoteLink::Vault(for_context(&link, context)),
        (true, false) => NoteLink::SplatOnly(for_context(&link, context)),
        (false, _) => NoteLink::SplatOnly(for_context(
            &format!("[[{}|{shown}]]", item.entry.id),
            context,
        )),
    }
}

impl CampaignLinks {
    fn index(&self) -> Option<Arc<ContentIndex>> {
        self.index.upgrade()
    }

    fn in_root<T>(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut SplatRoot) -> Result<T, String>,
    ) -> Result<T, String> {
        self.root
            .update(cx, |root, cx| {
                let done = act(root);
                cx.notify();
                done
            })
            .unwrap_or_else(|_| Err("Open a campaign first.".to_owned()))
    }
}

impl kit::LinkSource for CampaignLinks {
    fn revision(&self) -> u64 {
        self.generation
    }

    fn loading(&self) -> bool {
        self.index.strong_count() == 0
    }

    fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize) {
        self.index()
            .map_or_else(Default::default, |index| index.search_best(words, best))
    }

    fn row(&self, at: usize) -> Option<kit::PickerRow<NoteKey>> {
        note_row(&*self.index()?, at)
    }

    fn place(&self, key: &NoteKey) -> Option<usize> {
        self.index()?.at_file(key.id, &key.path)
    }

    fn link(&self, key: &NoteKey, shown: Option<&str>, context: LinkContext) -> Option<NoteLink> {
        let index = self.index()?;
        let at = index.at_file(key.id, &key.path)?;
        Some(written_link(&index, at, shown, context))
    }

    fn plan(&self, made: Made, context: LinkContext, cx: &mut App) -> Result<NewNote, String> {
        self.in_root(cx, |root| plan(root, made, context))
    }

    fn make(&self, new: &NewNote, cx: &mut App) -> Result<(), String> {
        self.in_root(cx, |root| make(root, new))
    }

    fn roll_npc(&self) -> Result<splat_content_ui::npc_generator::Generated, String> {
        let index = self
            .index()
            .ok_or_else(|| "The campaign’s notes are still loading.".to_owned())?;
        splat_content_ui::npc_generator::roll(&index.npc_tables())
    }

    fn reroll_npc_part(
        &self,
        npc: &mut splat_content_ui::npc_generator::Generated,
        part: splat_content_ui::npc_generator::Part,
    ) -> Result<(), String> {
        let index = self
            .index()
            .ok_or_else(|| "The campaign’s notes are still loading.".to_owned())?;
        npc.apply_fresh(
            splat_content_ui::npc_generator::Move::Reroll(part),
            &index.npc_tables(),
        )
    }
}

/// The campaign's notes for a `kit::Picker` (the plan's Scene field): the same search, rows and
/// links as every note editor's link picker.
pub(crate) struct Notes;

impl kit::PickerSource<SplatRoot> for Notes {
    type Key = NoteKey;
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
            Some(index) if !words.is_empty() => index.search_best(words, kit::note_editor::BEST).0,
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
    ) -> Vec<kit::PickerRow<NoteKey>> {
        let Some(index) = root.app.lookup.index() else {
            return Vec::new();
        };
        found[range.start.min(found.len())..range.end.min(found.len())]
            .iter()
            .filter_map(|&at| note_row(&index, at))
            .collect()
    }

    fn position(&self, root: &SplatRoot, found: &Vec<usize>, key: &NoteKey) -> Option<usize> {
        let at = root.app.lookup.index()?.at_file(key.id, &key.path)?;
        found.iter().position(|&other| other == at)
    }
}

/// The link a pick of `Notes` writes: the chosen note's, or a new note's for `Create`; or why
/// there is none, in the DM's words.
pub(crate) fn picked(root: &mut SplatRoot, pick: kit::Pick<NoteKey>) -> Result<String, String> {
    match pick {
        kit::Pick::Row(key) => root
            .app
            .lookup
            .index()
            .and_then(|index| {
                let at = index.at_file(key.id, &key.path)?;
                Some(written_link(&index, at, None, LinkContext::Prose))
            })
            .map(|link| link.text().to_owned())
            .ok_or_else(|| "That note is gone from the campaign.".to_owned()),
        kit::Pick::Create(name) => {
            let new = plan(root, Made::Note(name), LinkContext::Prose)?;
            make(root, &new)?;
            Ok(new.link)
        }
        kit::Pick::Clear => Err(String::new()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures in a temporary folder"
    )]
    use super::*;
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use kit::LinkSource as _;

    /// The link a pick writes reads back to the FILE chosen, or says it is Splat's only, before
    /// the pick and after: a note at the vault's root beside one of the same name in a folder,
    /// names that differ only by case, a literal `.md` in a name, `]]` and `|` in a file name,
    /// and a book's entry. The words a link shows stay as given; a table writes `\|`. An editor
    /// that keeps its source holds no old index alive.
    #[test]
    fn a_written_link_reads_back_to_the_file_chosen() {
        let mut shell = Shell::new("links-written", Seed::Campaign);
        let dir = shell.read(|root| root.app.campaigns.active_campaign().unwrap().path.clone());
        let files = [
            "Bran.md",
            "Places/Bran.md",
            "Folk/rook.md",
            "Folk/Rook.md",
            "Gate.md.md",
            "Odd]]Name.md",
            "Pipe|Name.md",
        ];
        for file in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let name = file
                .rsplit('/')
                .next()
                .unwrap()
                .strip_suffix(".md")
                .unwrap();
            std::fs::write(&path, format!("# {name}\n\nWords.\n")).unwrap();
        }
        shell.update(|root, _, _| {
            root.app.lookup.refresh();
            root.app.lookup.wait_for_load();
        });
        shell.settle();
        shell.read(|root| {
            let index = root.app.lookup.index().expect("the index");
            let mut book = None;
            for (at, item) in index.items.iter().enumerate() {
                let campaign = files.contains(&item.entry.path.as_str());
                if !campaign && book.is_some() || item.is_heading() {
                    continue;
                }
                if !campaign {
                    if item.entry.kind == "creature" {
                        book = Some(at);
                    } else {
                        continue;
                    }
                }
                let written = written_link(&index, at, None, LinkContext::Prose);
                let row = note_row(&index, at).expect("a row");
                let says = matches!(&row.detail, Some(kit::picker::Detail::Words(words)) if words.starts_with("Splat only"));
                match &written {
                    NoteLink::Vault(link) => {
                        let (target, _) = parsed(link).expect("one wiki link");
                        assert!(
                            leads_to(&index, &target, index.entry_of(at)),
                            "{link} reads back to {}",
                            item.entry.path
                        );
                        assert!(campaign && !says, "{link}: a vault link, and its row says so");
                    }
                    NoteLink::SplatOnly(link) => {
                        let (target, _) = parsed(link).expect("one wiki link");
                        assert!(
                            leads_to(&index, &target, index.entry_of(at)),
                            "{link} reads back to {} in Splat",
                            item.entry.path
                        );
                        assert!(says, "{}: its row says Splat only before the pick", item.entry.path);
                    }
                }
            }
            assert!(book.is_some(), "a book's entry was checked");
            let at = |path: &str| {
                index
                    .items
                    .iter()
                    .position(|item| item.entry.path == path)
                    .expect(path)
            };
            assert_eq!(
                written_link(&index, at("Places/Bran.md"), Some("a [b] c"), LinkContext::Prose),
                NoteLink::Vault("[[Places/Bran|a [b] c]]".to_owned()),
                "the words shown stay as given"
            );
            assert_eq!(
                written_link(&index, at("Places/Bran.md"), None, LinkContext::Table),
                NoteLink::Vault("[[Places/Bran\\|Bran]]".to_owned()),
                "a table writes \\|"
            );
        });
        // A source an editor keeps holds the index weakly: a new read frees the old one.
        let links = shell.update(|root, _, cx| campaign_links(root, cx));
        assert!(!links.loading(), "the source reads the index");
        shell.update(|root, _, _| {
            root.app.lookup.refresh();
            root.app.lookup.wait_for_load();
        });
        shell.settle();
        assert!(
            links.loading() && links.index().is_none(),
            "the old index is freed while the source lives"
        );
    }
}
