//! One reminder at a time, from the same index in World, Lookup and live scenes.
use super::{act, reader::Host};
use crate::{
    gui::{SplatRoot, kit, theme},
    lookup::ContentIndex,
    world::{
        Go,
        stories::{Cue, Reminder, is_story},
    },
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};
use splat_content_ui::note_editor::history::BodyRevision;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Default)]
pub(crate) struct Scene {
    key: Option<(u64, BodyRevision, usize)>,
    cues: Vec<Cue>,
    selected: usize,
}

impl Scene {
    /// Resolve a scene's links once, even if the same person occurs several times.
    pub(crate) fn live(
        &mut self,
        index: &ContentIndex,
        revision: BodyRevision,
        at: usize,
        section: &str,
        cx: &mut Context<SplatRoot>,
    ) -> Option<AnyElement> {
        let key = (index.generation(), revision, at);
        if self.key != Some(key) {
            let h = crate::sessions::headings(section);
            let comments = splat_content_ui::note_editor::comments::Commented::of(section);
            let mut targets = BTreeSet::new();
            for block in h.blocks(section, 0..section.len()) {
                if matches!(block.kind, crate::sessions::Kind::Code { .. }) {
                    continue;
                }
                for (range, embed, target, _) in
                    crate::world::each_link(&section[block.lines.clone()])
                {
                    if !embed
                        && !comments.holds(block.lines.start + range.start)
                        && let Go::Item(target, _) = index.resolve_link(&target, None)
                    {
                        targets.insert(target);
                    }
                }
            }
            self.cues = targets
                .into_iter()
                .flat_map(|target| index.stories.at(target))
                .collect();
            self.key = Some(key);
            self.selected = 0;
        }
        let cue = *self.cues.get(self.selected)?;
        let mut line = reminder(index, cue, None, 0, cx);
        let count = self.cues.len();
        if count > 1 {
            let next = (self.selected + 1) % count;
            line = line.child(
                kit::Button::quiet(
                    "story-next",
                    format!("Next · {} of {count}", self.selected + 1),
                )
                .density(theme::Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    let scene = &mut root.pages.world.scene;
                    if scene.key == Some(key) {
                        scene.selected = next;
                    }
                })),
            );
        }
        Some(line.into_any_element())
    }
}

fn cues(index: &ContentIndex, at: usize) -> impl Iterator<Item = Cue> + '_ {
    (0..index.items[at].reminders.len())
        .map(move |i| (at, i))
        .chain(
            index
                .stories
                .at(at)
                .filter(move |&(source, _)| source != at),
        )
}

fn open(root: &mut SplatRoot, host: Host, index: &ContentIndex, at: usize) {
    match host {
        Host::World => root.app.world_page.press_open(index, at, None),
        Host::Lookup => root.app.lookup.open_id(index.items[at].entry.id),
    }
}

fn record(root: &mut SplatRoot, host: Host, id: uuid::Uuid, cue: &Reminder) {
    let Some((campaign, index)) = super::world(root) else {
        return;
    };
    let Some(at) = index.position(id) else { return };
    open(root, host, &index, at);
    host.reader(root)
        .open_reminder(campaign.id, &index.items[at], cue.clone());
}

fn reminder(
    index: &ContentIndex,
    (at, i): Cue,
    source: Option<(Host, usize)>,
    row: usize,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let story = &index.items[at];
    let id = story.entry.id;
    let cue = story.reminders[i].clone();
    let host = source.map_or(Host::Lookup, |(host, _)| host);
    let key = |part| {
        source.map_or_else(
            || gpui::ElementId::from((part, row)),
            |(h, _)| h.id((part, row)),
        )
    };
    let name = story.entry.name.clone();
    let mut line = kit::wrapping_row().gap_x(theme::S).child(kit::text(
        theme::Type::Label,
        theme::colors().muted,
        "DM only",
    ));
    if source.is_none_or(|(_, current)| current != at) {
        line = line.child(
            kit::Link::new(key("story-open"), name.clone())
                .wrap()
                .on_click(act(cx, move |root, _, index, _, _| {
                    if let Some(at) = index.position(id) {
                        open(root, host, index, at);
                    }
                })),
        );
    }
    line.child(kit::body_text(cue.describe())).child(
        kit::Button::quiet(key("story-record"), "Record…")
            .name(format!("Record outcome for {name}"))
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| record(root, host, id, &cue))),
    )
}

/// The same cue may be reached from its target or from its source storyline.
pub(super) fn for_note(
    index: &Arc<ContentIndex>,
    at: usize,
    host: Host,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let mut shown = cues(index, at).peekable();
    if shown.peek().is_none() {
        return is_story(&index.items[at]).then(|| {
            kit::secondary_text(
                "Under Reminders, type a line like “- [[Court]] Ask about the seal”.",
            )
            .pt(theme::S)
            .into_any_element()
        });
    }
    let mut column = kit::v_flex().pt(theme::S);
    for (row, cue) in shown.by_ref().take(3).enumerate() {
        column = column.child(reminder(index, cue, Some((host, at)), row, cx));
    }
    if shown.peek().is_some() {
        let index = Arc::clone(index);
        column = column.child(
            kit::MenuButton::new(
                host.id("story-more"),
                kit::Button::quiet(host.id("story-more-button"), "More reminders").line_start(),
            )
            .items_when_open({
                let entity = cx.weak_entity();
                move || {
                    cues(&index, at)
                        .skip(3)
                        .map(|(j, n)| {
                            let entity = entity.clone();
                            let item = &index.items[j];
                            let id = item.entry.id;
                            let reminder = item.reminders[n].clone();
                            kit::MenuItem::keyed(
                                format!("story-{j}-{n}"),
                                format!("Record · {}", item.entry.name),
                            )
                            .detail(reminder.describe())
                            .on_click(move |_, _, cx| {
                                let _ = entity.update(cx, |root, cx| {
                                    record(root, host, id, &reminder);
                                    cx.notify();
                                });
                            })
                        })
                        .collect()
                }
            }),
        );
    }
    Some(column.into_any_element())
}
