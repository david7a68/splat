//! One reminder at a time, from the same index in World, Lookup and live scenes.
use super::{act, reader::Host};
use crate::gui::pages::sessions::planner::Scene as LiveScene;
use crate::{
    gui::{SplatRoot, kit, theme},
    lookup::ContentIndex,
    world::{
        Go,
        stories::{Cue, INLINE, Reminder, cues, is_story},
    },
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};
use splat_content_ui::note_editor::history::BodyRevision;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Default)]
pub(crate) struct Scene {
    key: Option<(
        u64,
        BodyRevision,
        LiveScene,
        Option<crate::lookup::NoteFile>,
    )>,
    prompt: Option<(uuid::Uuid, Reminder)>,
    cues: Vec<Cue>,
    selected: usize,
}

impl Scene {
    /// Resolve a scene's links once, even if the same person occurs several times.
    pub(crate) fn live(
        &mut self,
        index: &ContentIndex,
        revision: BodyRevision,
        scene: LiveScene,
        from: Option<crate::lookup::NoteFile>,
        section: &str,
        cx: &mut Context<SplatRoot>,
    ) -> Option<AnyElement> {
        let key = (index.generation(), revision, scene, from);
        if self.key.as_ref() != Some(&key) {
            let mut targets = BTreeSet::new();
            for (_, embed, name) in crate::world::visible_links(section) {
                if !embed && let Go::Item(target, _) = index.resolve_link(&name, key.3.as_ref()) {
                    targets.insert(target);
                }
            }
            self.cues = targets
                .into_iter()
                .flat_map(|target| index.stories.at(target))
                .collect();
            // A revision can change far from this scene. Index positions and
            // bullet offsets may move too, so keep the story and the cue itself.
            let previous = self
                .prompt
                .take()
                .filter(|_| self.key.as_ref().is_some_and(|old| old.2 == key.2));
            self.selected = self
                .cues
                .iter()
                .position(|&(at, i)| {
                    let item = &index.items[at];
                    previous.as_ref().is_some_and(|(id, reminder)| {
                        *id == item.entry.id && reminder.same_prompt(&item.reminders[i])
                    })
                })
                .unwrap_or(0);
            self.key = Some(key.clone());
        }
        let cue = *self.cues.get(self.selected)?;
        let item = &index.items[cue.0];
        self.prompt = Some((item.entry.id, item.reminders[cue.1].clone()));
        let line = reminder(index, cue, None, 0, cx);
        let count = self.cues.len();
        if count == 1 {
            // Keep room for the quiet action when it wraps onto its own line.
            return Some(line.pl(theme::S).into_any_element());
        }
        let next = (self.selected + 1) % count;
        let advance = kit::Button::quiet(
            "story-next",
            format!("Next · {} of {count}", self.selected + 1),
        )
        .density(theme::Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            let scene = &mut root.pages.world.scene;
            if scene.key.as_ref() == Some(&key) {
                scene.selected = next;
            }
        }));
        Some(
            kit::button::inset_toolbar(advance)
                .flex_wrap()
                .items_start()
                .gap_y(gpui::px(0.))
                .child(line.min_w_0().max_w_full())
                .into_any_element(),
        )
    }
}

fn action(story: &str, prompt: &str) -> String {
    format!("Log outcome for {story} · {prompt}")
}

fn open(root: &mut SplatRoot, host: Host, index: &ContentIndex, at: usize) {
    match host {
        Host::World => root.app.world_page.press_open(index, at, None),
        Host::Lookup => root.app.lookup.open_id(index.items[at].entry.id),
    }
}

fn record(
    root: &mut SplatRoot,
    host: Host,
    id: uuid::Uuid,
    cue: &Reminder,
    from: Option<uuid::Uuid>,
) {
    let Some((campaign, index)) = super::world(root) else {
        return;
    };
    let Some(at) = index.position(id) else { return };
    open(root, host, &index, at);
    host.reader(root)
        .open_reminder(campaign.id, &index.items[at], cue.clone(), from);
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
    let from = source.map(|(_, current)| index.items[current].entry.id);
    let key = |part| {
        source.map_or_else(
            || gpui::ElementId::from((part, row)),
            |(h, _)| h.id((part, row)),
        )
    };
    let name = index.shown_name(at);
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
    let prompt = cue.describe();
    let label = action(&name, &prompt);
    let prompt = kit::body_text(prompt).min_w_0().max_w_full();
    line = line
        .child(prompt)
        .child(kit::button::line([kit::Button::quiet(
            key("story-record"),
            "Log outcome…",
        )
        .name(label)
        .density(theme::Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            record(root, host, id, &cue, from)
        }))]));
    if let Some(warning) = index.stories.warning((at, i)) {
        line = line.child(kit::secondary_text(warning.to_owned()).w_full());
    }
    line
}

/// The same cue may be reached from its target or from its source storyline.
pub(super) fn for_note(
    index: &Arc<ContentIndex>,
    at: usize,
    host: Host,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let mut shown = cues(index, at).peekable();
    shown.peek()?;
    // The story already has the prompts in its editable text. Keep a single action
    // above the note. A linked person or place still shows the actual prompts.
    let story = is_story(&index.items[at]);
    let inline = if story { 0 } else { INLINE };
    let from = index.items[at].entry.id;
    let mut column = kit::v_flex().pt(if story { gpui::px(0.0) } else { theme::S });
    for (row, cue) in shown.by_ref().take(inline).enumerate() {
        column = column.child(reminder(index, cue, Some((host, at)), row, cx));
    }
    if shown.peek().is_some() {
        let index = Arc::clone(index);
        let menu = kit::MenuButton::new(
            host.id("story-more"),
            kit::Button::quiet(
                host.id("story-more-button"),
                if story {
                    "Log outcome…"
                } else {
                    "More reminders"
                },
            )
            .density(theme::Density::Read),
        )
        .items_when_open({
            let entity = cx.weak_entity();
            move || {
                let mut previous = None;
                cues(&index, at)
                    .skip(inline)
                    .map(|(j, n)| {
                        let entity = entity.clone();
                        let item = &index.items[j];
                        let id = item.entry.id;
                        let reminder = item.reminders[n].clone();
                        let mut choice =
                            kit::MenuItem::keyed(format!("story-{j}-{n}"), reminder.describe())
                                .accessible_name(action(
                                    &index.shown_name(j),
                                    &reminder.describe(),
                                ));
                        if previous.replace(j) != Some(j) {
                            choice = choice.heading_before(index.shown_name(j));
                        }
                        if let Some(warning) = index.stories.warning((j, n)) {
                            choice = choice.detail(warning.to_owned());
                        }
                        choice.on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |root, cx| {
                                record(root, host, id, &reminder, Some(from));
                                cx.notify();
                            });
                        })
                    })
                    .collect()
            }
        });
        column = if story {
            column.child(menu)
        } else {
            column.child(kit::button::toolbar(menu))
        };
    }
    Some(column.into_any_element())
}
