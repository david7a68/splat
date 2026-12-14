//! The Library's header (`show`'s title line): the title and its count, `New entry`, the
//! package controls and the issues count with its menu; then the line a page with no campaign
//! shows under it.
use crate::gui::theme::{Density, READER_MEASURE, S, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::IssuePages;
use crate::lookup::ContentIndex;
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window};
use std::sync::Arc;

#[cfg(test)]
thread_local! {
    /// Tests only: the issues menu's rows made by a render, on this thread.
    pub(super) static ISSUE_ROWS_DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn render(
    root: &mut SplatRoot,
    index: &Option<Arc<ContentIndex>>,
    width: f32,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let header = root.app.library.header(
        &root.app.campaigns,
        index.as_ref(),
        width >= f32::from(READER_MEASURE),
    );
    let mut actions = Vec::new();
    let defer_new =
        header.no_campaign.is_some() && header.new_entry.as_ref().is_some_and(Option::is_some);
    if let Some(blocked) = header.new_entry {
        actions.push(
            kit::Button::secondary("library-new", "New entry")
                .opens_form()
                .icon(icons::ADD)
                .blocked(blocked)
                .on_click(kit::clicked(cx, super::new_item))
                .into_any_element(),
        );
    }
    actions.push(
        kit::Button::quiet("library-reload", "Reload from disk")
            .icon(icons::REFRESH)
            .blocked(header.packages_blocked.clone())
            .on_click(kit::clicked(cx, |root| {
                let ctx = root.ctx.clone();
                root.app.library.reload(&ctx, &root.app.campaigns);
            }))
            .into_any_element(),
    );
    actions.push(
        kit::Button::quiet("library-packages", "Manage packages…")
            .icon(icons::SETTINGS)
            .blocked(header.packages_blocked)
            .on_click(kit::clicked(cx, |root| {
                root.app.library.toggle_package_form();
            }))
            .into_any_element(),
    );
    if defer_new {
        actions.rotate_left(1);
    }
    if let Some(issues) = header.issues {
        let (icon, color) = if issues.unreadable {
            (icons::ERROR, c.result.error)
        } else {
            (icons::WARN, c.result.warning)
        };
        // The menu's rows are made only in a frame where it is open.
        let entity = cx.entity();
        let menu = move |window: &mut Window, cx: &mut gpui::App| {
            let pages =
                window.use_keyed_state("library-issue-page", cx, |_, _| IssuePages::default());
            let rows = pages.update(cx, |pages, _| {
                pages.rows(&issues.links, &issues.lines, issues.stopped.as_ref(), 5)
            });
            #[cfg(test)]
            ISSUE_ROWS_DRAWN.with(|made| made.set(made.get() + rows.len()));
            // Only the popover scrolls, so Tab and Page Down can reveal wrapped faults.
            let mut content = kit::v_flex().gap(XS).max_w(READER_MEASURE);
            if let Some(lock) = &issues.open_lock {
                content = content.child(kit::secondary_text(lock.clone()));
            }
            for (row, (link, words, detail)) in rows.into_iter().enumerate() {
                let Some(link) = link.filter(|_| issues.open_lock.is_none()) else {
                    content = content.child(kit::secondary_text(words.clone()));
                    continue;
                };
                let mut action = kit::link(
                    ElementId::Name(format!("library-issue-{row}").into()),
                    words.clone(),
                )
                .small()
                .wrap();
                if detail != words {
                    action = action.hint(detail.clone());
                }
                content = content.child(action.on_click(window.listener_for(
                    &entity,
                    move |root: &mut SplatRoot, _, window, cx| {
                        let index = super::link_index(root);
                        root.app.library.open_broken(link, index.as_ref());
                        kit::menu::close_open_popup(window, cx);
                        cx.notify();
                    },
                )));
            }
            let number = pages.read(cx).number();
            let more = pages.read(cx).has_next();
            if number > 1 || more {
                let turn = |forward| {
                    window.listener_for(&pages, move |pages, _, _, cx| {
                        pages.turn(forward);
                        cx.notify();
                    })
                };
                content = content.child(
                    kit::h_flex()
                        .gap(XS)
                        .child(kit::secondary_text(format!("Page {number}")))
                        .child(
                            kit::Button::quiet("library-issues-prev", "Previous")
                                .density(Density::Read)
                                .blocked((number == 1).then_some("First page."))
                                .on_click(turn(false)),
                        )
                        .child(
                            kit::Button::quiet("library-issues-next", "Next")
                                .density(Density::Read)
                                .blocked((!more).then_some("Last page."))
                                .on_click(turn(true)),
                        ),
                );
            }
            content.into_any_element()
        };
        actions.push(
            kit::Popover::on_status(
                "library-issues",
                kit::status_link(
                    "library-issues-link",
                    kit::Status::new(icon, issues.word.clone(), color),
                ),
                menu,
            )
            .into_any_element(),
        );
    }
    let mut column = kit::page_header("Library", header.context.map(Into::into), actions);
    if let Some(action) = header.no_campaign {
        column = column.child(
            kit::wrapping_row()
                .gap(S)
                .pb(S)
                .child(kit::secondary_text(crate::Page::Library.purpose()))
                .child(kit::secondary_text(if root.app.campaigns.modules().is_empty() {
                    "Open a campaign or add a package to create and copy entries. NPC notes need a campaign."
                } else {
                    "Open a campaign to make NPC notes or use entries in a fight."
                }))
                .child(
                    kit::Button::quiet("library-no-campaign", action)
                        .density(Density::Read)
                        .line_start()
                        .on_click(cx.listener(|root, _, window, cx| {
                            if root.app.campaigns.all().is_empty() {
                                root.app.library.ask_for_settings();
                                cx.notify();
                            } else {
                                kit::menu::open_popup("active-campaign", window, cx);
                            }
                        })),
                ),
        );
    }
    column.into_any_element()
}
