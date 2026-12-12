//! Note paste formats. Linux can offer files and HTML separately from the
//! text and image formats that GPUI reads.

use super::NewImage;
use gpui::{ClipboardEntry, ClipboardItem};
use std::path::PathBuf;

#[cfg(any(target_os = "linux", test))]
use htmd::element_handler::{Element, Handlers};
#[cfg(any(target_os = "linux", test))]
use splat_content_ui::note_editor::web_link;

/// Take an image with no words, or a whole list of local image files. Leave
/// ordinary text available for the editor's link, Markdown and plain paste.
pub(super) fn images(
    item: &mut Option<ClipboardItem>,
    text: Option<&str>,
) -> Option<Vec<NewImage>> {
    let paths: Vec<_> = match item.as_ref().map(ClipboardItem::entries) {
        Some([ClipboardEntry::ExternalPaths(files)]) => files.paths().to_vec(),
        Some(_) if text.is_none() => {
            return item.take()?.into_entries().find_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(vec![NewImage::Pasted { bytes: image.bytes }]),
                _ => None,
            });
        }
        Some(_) => text?.lines().map(local_file).collect::<Option<_>>()?,
        // GPUI can miss a file manager's text/uri-list when it offers no text.
        #[cfg(all(target_os = "linux", not(test)))]
        None => arboard::Clipboard::new().ok()?.get().file_list().ok()?,
        #[cfg(any(not(target_os = "linux"), test))]
        None => return None,
    };
    if paths.is_empty() {
        return None;
    }
    paths
        .into_iter()
        .map(|path| {
            crate::world::attach::shown_extension(path.extension()?.to_str()?)?;
            (path.is_absolute() && path.is_file()).then_some(NewImage::File(path))
        })
        .collect()
}

fn local_file(line: &str) -> Option<PathBuf> {
    if !line.starts_with("file://") || line.chars().any(char::is_whitespace) {
        return None;
    }
    let url = url::Url::parse(line).ok()?;
    if url.host().is_some() || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    url.to_file_path().ok()
}

pub(crate) fn markdown(_clipboard: Option<&gpui::ClipboardItem>) -> Option<String> {
    #[cfg(test)]
    let html = _clipboard?.metadata()?.clone();
    #[cfg(all(target_os = "linux", not(test)))]
    let html = arboard::Clipboard::new().ok()?.get().html().ok()?;

    #[cfg(any(target_os = "linux", test))]
    {
        convert(&html)
    }
    #[cfg(not(any(target_os = "linux", test)))]
    {
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn convert(html: &str) -> Option<String> {
    use pulldown_cmark::{Event, Tag};

    let markdown = htmd::HtmlToMarkdown::builder()
        .skip_tags(vec!["head", "script", "style", "img", "svg", "iframe"])
        .add_handler(vec!["a"], |handlers: &dyn Handlers, element: &Element| {
            if element.node.attr("href").is_some_and(|url| web_link(&url)) {
                handlers.fallback(element)
            } else {
                Some(handlers.walk_children(element.node, element.context))
            }
        })
        .build()
        .convert(html)
        .ok()?;
    // Check the emitted Markdown with the same syntax and URL rule as the editor.
    (!markdown.trim().is_empty()
        && splat_content::content::source_events(&markdown).all(|(event, _)| match event {
            Event::Start(Tag::Link { dest_url, .. }) => web_link(&dest_url),
            Event::Start(Tag::Image { .. }) | Event::Html(_) | Event::InlineHtml(_) => false,
            _ => true,
        }))
    .then_some(markdown)
}

#[cfg(test)]
#[test]
fn rich_paste_keeps_web_links_and_omits_active_html() {
    let html = concat!(
        r#"<p><a href="https://example.com/">Safe</a> "#,
        r#"<a href="javascript:alert(1)"><b>Blocked</b></a></p>"#,
        "<script>alert(1)</script><style>p{color:red}</style>",
        "<!-- splat:inventory -->",
    );
    assert_eq!(
        convert(html).as_deref(),
        Some("[Safe](https://example.com/) **Blocked**")
    );
    assert!(convert("<script>alert(1)</script>").is_none());
}
