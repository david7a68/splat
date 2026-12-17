//! Jump within the current visit's note, from its headings or the search
//! excerpts. Keep the clicked occurrence even when several lines read alike.
use super::{Host, SplatRoot, kit};
use crate::world::{Nav, Passage};
use gpui::Context;
use uuid::Uuid;

pub(super) fn menu(
    root: &SplatRoot,
    host: Host,
    campaign: Uuid,
    id: Uuid,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let entity = cx.weak_entity();
    let texts = root.app.world_notes.texts().clone();
    let words = texts.word_count(campaign, id).unwrap_or(0);
    let index = root.app.lookup.index();
    let search = match host {
        Host::World => root.app.world_page.search(),
        Host::Lookup => root.app.lookup.query(),
    }
    .to_owned();
    kit::note_outline::button(host.id("world-outline"), host.id("world-sections"), words)
        .items_when_open(move || {
            let Some(snapshot) = texts.snapshot(campaign, id) else {
                return Vec::new();
            };
            let headings = snapshot.headings();
            let jump = move |target: Passage, cx: &mut gpui::App| {
                let _ = entity.update(cx, |root, cx| {
                    if root.app.campaigns.active_id() == Some(campaign)
                        && let Some(index) = root.app.lookup.index()
                        && let Some(at) = index.position(id)
                    {
                        host.reader(root).show_passage(Some(id), Some(target));
                        host.take_nav(root, Nav::Item(at), &index);
                        host.jump(root).resume_text = Some(id);
                        cx.notify();
                    }
                });
            };
            let mut choices = Vec::new();
            let terms = crate::matching::search_terms(
                &crate::lookup::filters::Query::parse(&search).text,
                host == Host::World,
            );
            if !terms.is_empty()
                && let Some(index) = index
                && let Some(at) = index.position(id)
            {
                for line in &index.items[at].lines {
                    let Some((shown, target)) = line.search_excerpt(&terms) else {
                        continue;
                    };
                    let jump = jump.clone();
                    let n = line.source.number + 1;
                    let label = line.heading.as_ref().map_or_else(
                        || format!("Line {n}"),
                        |heading| format!("{heading} · Line {n}"),
                    );
                    let mut choice = kit::MenuItem::keyed(format!("match-{n}"), label)
                        .detail(shown)
                        .on_click(move |_, _, cx| jump(target.clone(), cx));
                    if choices.is_empty() {
                        choice = choice.heading_before("Search matches");
                    }
                    choices.push(choice);
                }
            }
            let order = headings.clone();
            let mut outline = kit::note_outline::choices(&headings, move |index, _, cx| {
                let words = order.as_slice()[index].words.clone();
                jump(Passage::Section { index, words }, cx);
            });
            if !choices.is_empty()
                && let Some(first) = outline.first_mut()
            {
                *first = first.clone().heading_before("Sections");
            }
            choices.extend(outline);
            choices
        })
}
