//! Turn one displayed mention into a link, at its source line only.
use super::{SplatRoot, reader::Host, world};
use crate::matching::{FindOptions, Needle};
use crate::world::{aliases, edit, lines::Line, lines::SourceLine};
use gpui::Context;
use pulldown_cmark::{Event, Tag, TagEnd};
use splat::content::{links::with_edits, written::keep_leads};
use splat_note_editor::{NoteModel, parse};
use std::ops::Range;
use uuid::Uuid;

const BREAKS_A_LINK: &str =
    "A link here would break another link in this note. Open the note to edit this mention.";

/// The first name in the line that the DM saw: its words, its place and the heading above it.
fn name_range(body: &str, title: &str, seen: &Line, names: &[&str]) -> Option<Range<usize>> {
    let lines = crate::world::lines::lines(body, title, &Default::default());
    let mut same = lines.iter().filter(|line| line.source == seen.source);
    let line = same.find(|line| line.heading == seen.heading)?;
    let within = line.source.range(body)?;
    let hidden = splat_content_ui::note_editor::comments::comments(body);
    let needles: Vec<_> = names
        .iter()
        .map(|name| {
            Needle::with_options(
                name,
                FindOptions {
                    whole_word: true,
                    match_case: false,
                },
            )
        })
        .collect();
    let mut nested = 0usize;
    for (event, range) in parse(body) {
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => nested += 1,
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => {
                nested = nested.saturating_sub(1)
            }
            Event::Text(_)
                if nested == 0 && range.start < within.end && range.end > within.start =>
            {
                let part = range.start.max(within.start)..range.end.min(within.end);
                let hit = needles
                    .iter()
                    .flat_map(|needle| needle.matches(body, part.clone()))
                    .filter(|hit| {
                        !hidden
                            .iter()
                            .any(|range| range.start < hit.end && hit.start < range.end)
                    })
                    .min_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
                if hit.is_some() {
                    return hit;
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn link_mention(
    root: &mut SplatRoot,
    host: Host,
    source: Uuid,
    target: Uuid,
    line: SourceLine,
    generation: u64,
    cx: &mut Context<SplatRoot>,
) {
    let Some((campaign, index)) = world(root) else {
        return;
    };
    let (Some(at), Some(to)) = (index.position(source), index.position(target)) else {
        return;
    };
    let from = &index.items[at];
    let item = &index.items[to];
    cx.notify();
    if index.generation() != generation
        || !edit::editable_text(from, &index)
        || index.campaign.as_ref().map(|owner| owner.id) != Some(campaign.id)
        || index.duplicate_copies(from).is_some()
        || index.duplicate_copies(item).is_some()
    {
        let acts = &mut host.reader(root).acts;
        acts.refuse("The notes changed. Choose the mention again.");
        return;
    }
    let mut passage = None;
    let saved = host
        .reader(root)
        .link_mention(from, &item.entry.name, |body| {
            let mut names = aliases(&item.entry);
            names.push(&item.entry.name);
            let mut lines = from.lines.iter();
            let hit = lines
                .find(|seen| seen.source == line)
                .and_then(|seen| name_range(body, &from.entry.name, seen, &names))
                .ok_or("The mention changed. Open the source note to check its words.")?;
            let mut model = NoteModel::new(body);
            model.set_managed(Some(crate::world::texts::managed_block));
            let context = model
                .link_context_for(&hit)
                .ok_or("Open the note to edit this mention.")?;
            let link =
                crate::gui::links::written_link(&index, to, Some(&body[hit.clone()]), context)?;
            let edits = vec![(hit.clone(), link.text().to_owned())];
            let (edits, lost) = keep_leads(body, edits);
            if lost.is_some() {
                return Err(BREAKS_A_LINK.to_owned());
            }
            let after = with_edits(body, &edits);
            passage = Some(crate::world::Passage::Excerpt(
                line.after(&after, &edits),
                Some(body[hit].to_owned()),
            ));
            Ok(after)
        });
    if saved {
        root.app.lookup.files_written(index.changed_note(source));
        host.reader(root).show_passage(Some(source), passage);
        host.go(root, &index, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_are_scoped_to_visible_prose_in_the_original_passage() {
        let body = "Ash guards the gate.\n\nAshfall, %%Ash%%, `Ash`, [[Home|Ash]] and ASH Hill.";
        let lines = crate::world::lines::lines(body, "Road", &Default::default());
        let last = lines.last().unwrap();
        let hit = name_range(body, "Road", last, &["Ash", "Ash Hill"]).unwrap();
        assert_eq!(&body[hit], "ASH Hill");
        assert!(name_range(&body.replace("Hill", "Hut"), "Road", last, &["Ash"]).is_none());
        // The section of the mention went, and an equal line of the next one took its place.
        let two = "## East\nAsh waits.\n## West\nAsh waits.\n";
        let east = &crate::world::lines::lines(two, "Road", &Default::default())[1];
        assert!(name_range(two, "Road", east, &["Ash"]).is_some());
        assert!(name_range(&two[two.find("## West").unwrap()..], "Road", east, &["Ash"]).is_none());
    }
}
