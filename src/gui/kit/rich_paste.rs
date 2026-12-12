//! HTML is a separate clipboard format on Linux. The note paste paths can use
//! it when the compositor provides it, with their usual paste as the fallback.

#[cfg(any(target_os = "linux", test))]
use htmd::element_handler::{Element, Handlers};
#[cfg(any(target_os = "linux", test))]
use splat_content_ui::note_editor::web_link;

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
