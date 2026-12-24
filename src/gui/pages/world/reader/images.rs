//! The picture of a note from a file, the clipboard or a drop. The text of a note takes images the same
//! way (`links::attach`): a file from outside the campaign is copied in, one from inside is named.
use super::{Host, SplatRoot};
use crate::gui::{kit, theme};
use crate::lookup::{Changed, ContentIndex, Item};
use crate::world::{InlineField, attach, edit};
use gpui::{Context, InteractiveElement, Styled, Window};
use kit::NewImage;
use splat::content::links::Inside;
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
            set(root, host, id, Some(NewImage::File(path)));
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
    if item.entry.kind != "world" || !edit::editable(item, index) {
        return head;
    }
    let id = item.entry.id;
    head.drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(theme::colors().hover))
        .on_drop(cx.listener(
            move |root, files: &gpui::ExternalPaths, _: &mut Window, cx| {
                let first = files.paths().first().cloned();
                set(root, host, id, first.map(NewImage::File));
                cx.stop_propagation();
                cx.notify();
            },
        ))
}

/// Makes the image the picture of the note. Undo puts the old value back, and the file stays.
fn set(root: &mut SplatRoot, host: Host, id: Uuid, image: Option<NewImage>) {
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return;
    };
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let reader = host.reader(root);
    let shown = index.position(id).filter(|_| reader.showing() == Some(id));
    let Some(at) = shown else {
        return;
    };
    let note = campaign.path.join(&index.items[at].entry.path);
    let field = InlineField::Image;
    let attached = match image {
        _ if reader.field_unsaved(field) => Err(WAITS.to_owned()),
        None => Err(NO_IMAGE.to_owned()),
        // Before the copy: a value that Splat cannot read takes no picture.
        Some(image) => match reader.refuses(field) {
            Some(why) => Err(why),
            None => crate::gui::links::attach(&campaign.path, &note, image),
        },
    };
    let (embed, made) = match attached {
        Ok(attached) => attached,
        Err(why) => return reader.acts.refuse(why),
    };
    let target = Inside::whole(embed.trim_start_matches('!')).map_or(&*embed, |link| link.target);
    let given = reader.give_words(field, target);
    if let Some((made, _)) = made {
        if given.is_err() {
            // The note did not take it, so the copy goes too.
            let _ = attach::unmake(&made);
        } else if let Ok(inside) = made.path.strip_prefix(&campaign.path) {
            let inside = inside.to_string_lossy().replace('\\', "/");
            let written = Changed::note(campaign.id, &inside);
            root.app.lookup.files_written(written);
        }
    }
    if let Err(why) = given {
        host.reader(root).acts.refuse(why);
    }
    host.settle(root, &index);
}

const WAITS: &str = "Save or discard your words for the picture first.";
const NO_IMAGE: &str =
    "The clipboard has no image. Copy a picture or an image file, then try again.";
