//! The picture of a note from a file, the clipboard or a drop. The text of a note takes images the same
//! way (`links::prepare_images`): a file from outside the campaign is copied in, one from inside is named.
use super::{Host, SplatRoot};
use crate::gui::links::ImagePlace::Portrait;
use crate::gui::{kit, links, theme};
use crate::lookup::{Changed, ContentIndex, Item};
use crate::persistence::Campaign;
use crate::world::{InlineField, edit, indexed_path};
use gpui::{Context, InteractiveElement, Styled, Window};
use kit::NewImage;
use splat::content::links::Inside;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

/// The choices for a value that is a picture.
pub(super) fn items(
    host: Host,
    id: Uuid,
    label: &str,
    blocked: Option<&str>,
    cx: &mut Context<SplatRoot>,
) -> [kit::MenuItem; 2] {
    let small = label.to_lowercase();
    let item = |words: String| kit::MenuItem::new(words).blocked(blocked.map(str::to_owned));
    let choose = cx.listener(move |root, _: &gpui::ClickEvent, _, cx| {
        let campaign = root.app.campaigns.active_campaign();
        let folder = campaign.map(|campaign| campaign.path);
        if let Some(path) = crate::hermetic::pick_image(folder.as_deref()) {
            set(root, host, id, Some(NewImage::File(path)), cx);
            cx.notify();
        }
    });
    let paste = cx.listener(move |root, _: &gpui::ClickEvent, _, cx| {
        let mut clipboard = cx.read_from_clipboard();
        let text = clipboard.as_ref().and_then(|item| item.text());
        let images = kit::rich_paste::images(&mut clipboard, text.as_deref());
        set(
            root,
            host,
            id,
            images.and_then(|images| images.into_iter().next()),
            cx,
        );
        cx.notify();
    });
    [
        item(format!("Choose {small}…")).on_click(choose),
        item(format!("Paste {small}")).on_click(paste),
    ]
}

/// The head of a note takes a picture that the DM drops on it.
pub(super) fn takes(
    head: gpui::Div,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    if !edit::editable(item, index) {
        return head;
    }
    let id = item.entry.id;
    head.drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(theme::colors().hover))
        .on_drop(cx.listener(
            move |root, files: &gpui::ExternalPaths, _: &mut Window, cx| {
                let first = files.paths().first().cloned();
                set(root, host, id, first.map(NewImage::File), cx);
                cx.stop_propagation();
                cx.notify();
            },
        ))
}

/// Ask at the press and again before publishing a copy. The reader can keep a hidden note.
fn destination(
    root: &mut SplatRoot,
    host: Host,
    id: Uuid,
) -> Option<(Campaign, Arc<ContentIndex>, usize)> {
    let shown = match host {
        Host::World => super::super::reading(root),
        Host::Lookup => crate::gui::pages::lookup::reading(root),
    };
    let (campaign, index) = super::super::world(root)?;
    let at = index.position(id)?;
    let reader = host.reader(root);
    if shown != Some(id)
        || reader.showing() != Some(id)
        || !edit::editable(&index.items[at], &index)
    {
        return None;
    }
    Some((campaign, index, at))
}

fn accepts(root: &mut SplatRoot, host: Host) -> Result<(), String> {
    let reader = host.reader(root);
    if reader.field_unsaved(InlineField::Image) {
        return Err(WAITS.into());
    }
    reader.refuses(InlineField::Image).map_or(Ok(()), Err)
}

#[derive(PartialEq)]
pub(super) struct Target {
    id: Uuid,
    visit: u64,
    before: String,
    words: String,
}

/// Undo puts the old value back and leaves the file.
fn set(
    root: &mut SplatRoot,
    host: Host,
    id: Uuid,
    image: Option<NewImage>,
    cx: &mut Context<SplatRoot>,
) {
    let Some((campaign, index, at)) = destination(root, host, id) else {
        return;
    };
    if let Err(why) = accepts(root, host) {
        return host.reader(root).acts.refuse(why);
    }
    let Some(image) = image else {
        return host.reader(root).acts.refuse(NO_IMAGE);
    };
    let entry = &index.items[at].entry;
    let note = entry.path.clone();
    let field = InlineField::Image;
    let before = field.read(entry);
    let words = host
        .reader(root)
        .field_words(field)
        .unwrap_or(&before)
        .to_owned();
    let visit = host.jump(root).passage;
    let target = Target {
        id,
        visit,
        before,
        words,
    };
    let picture = &mut host.jump(root).picture;
    let images = vec![image];
    let waiting = match picture.start(campaign.id, Path::new(&note), Portrait, target, &images) {
        Ok(waiting) => waiting,
        Err(why) => return host.reader(root).acts.refuse(why),
    };
    let preparing = links::prepare_images(&campaign, Path::new(&note), images, cx);
    cx.spawn(async move |this, cx| {
        let Some((_, image)) = preparing.await.pop() else {
            return;
        };
        let _ = this.update(cx, |root, cx| {
            cx.notify();
            if host.jump(root).passage != visit
                || !host.jump(root).picture.owns(&waiting)
                || root.app.campaigns.active_id() != Some(campaign.id)
            {
                return waiting.finish(root, None);
            }
            let Some((now, index, at)) = destination(root, host, id) else {
                return waiting.finish(root, None);
            };
            let entry = &index.items[at].entry;
            let ready = accepts(root, host).and_then(|()| {
                let Target { before, words, .. } = &waiting.target;
                if now.path != campaign.path || note != entry.path || *before != field.read(entry) {
                    return Err(
                        splat_campaign::file_batch::Refusal::Changed.words(Path::new(&note))
                    );
                }
                if host.reader(root).field_words(field).unwrap_or(before) != words {
                    return Err(WAITS.into());
                }
                image.and_then(links::Image::publish)
            });
            let kit::Attached { embed, made } = match ready {
                Ok(attached) => attached,
                Err(why) => {
                    host.reader(root).acts.refuse(why);
                    return waiting.finish(root, Some(Portrait));
                }
            };
            let target =
                Inside::whole(embed.trim_start_matches('!')).map_or(&*embed, |link| link.target);
            let given = host.reader(root).give_words(field, target);
            host.settle(root, &index);
            if let Err(why) = given {
                host.reader(root).acts.refuse(why);
                if let Some((made, _)) = made {
                    links::discard_images(vec![made], cx, move |root, errors| {
                        if host.jump(root).passage == visit
                            && root.app.campaigns.active_id() == Some(campaign.id)
                            && host.reader(root).showing() == Some(id)
                        {
                            host.reader(root).acts.refuse(errors);
                        }
                    });
                }
            } else if let Some((made, _)) = made {
                let inside = indexed_path(&campaign.path, &made.path);
                root.app
                    .lookup
                    .files_written(Changed::note(campaign.id, &inside));
            }
            waiting.finish(root, Some(Portrait));
        });
    })
    .detach();
}

const WAITS: &str = "Save or discard your words for the picture first.";
const NO_IMAGE: &str =
    "The clipboard has no image. Copy a picture or an image file, then try again.";
