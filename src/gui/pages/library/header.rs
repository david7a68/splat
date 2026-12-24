//! The title line of the Library: its acts, and the menu of the files to fix.
use crate::gui::theme::{Density, L, READER_MEASURE, S, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{DiskChange, Issues};
use crate::lookup::ContentIndex;
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window};
use std::sync::Arc;

const PAGE: usize = 5;

/// The menu of the files to fix, a page at a time.
fn issues_menu(
    issues: Arc<Issues>,
    stopped: Option<String>,
    lock: Option<String>,
    cx: &Context<SplatRoot>,
) -> impl Fn(&mut Window, &mut gpui::App) -> AnyElement + 'static {
    let entity = cx.entity();
    move |window, cx| {
        let page = window.use_keyed_state("library-issue-page", cx, |_, _| 0_usize);
        let last = issues.rows.len().saturating_sub(1) / PAGE;
        let at = (*page.read(cx)).min(last);
        let mut content = kit::v_flex().gap(XS).max_w(READER_MEASURE);
        for words in lock.iter().chain(&stopped) {
            content = content.child(kit::secondary_text(words.clone()));
        }
        if last > 0 {
            content = content.w(READER_MEASURE).max_w_full().child(
                kit::Pager::new(
                    "library-issues",
                    (at > 0).then_some(false),
                    (at < last).then_some(true),
                )
                .density(Density::Read)
                .count(format!("Page {}", at + 1))
                .on_turn(window.listener_for(&page, move |page, &forward, _, cx| {
                    *page = if forward { at + 1 } else { at - 1 };
                    cx.notify();
                }))
                .pl(S),
            );
        }
        let rows = issues.rows.iter().skip(at * PAGE).take(PAGE);
        for (row, issue) in rows.enumerate() {
            let Some(file) = issue.file.clone().filter(|_| lock.is_none()) else {
                content = content.child(kit::secondary_text(issue.words.clone()));
                continue;
            };
            let id = ElementId::Name(format!("library-issue-{row}").into());
            let action = kit::link(id, issue.words.clone()).small().wrap();
            content = content.child(action.on_click(window.listener_for(
                &entity,
                move |root: &mut SplatRoot, _, window, cx| {
                    root.app.library.open_broken(&file);
                    kit::menu::close_open_popup(window, cx);
                    cx.notify();
                },
            )));
        }
        content.into_any_element()
    }
}

fn issues(
    root: &SplatRoot,
    index: Option<&Arc<ContentIndex>>,
    cx: &Context<SplatRoot>,
) -> Option<kit::MenuButton> {
    let library = &root.app.library;
    let loaded = library.loaded.as_ref()?;
    let issues = loaded.issues(index);
    // The file of the open draft cannot be read any more.
    let stopped = library.open_note().and_then(|note| match &library.disk {
        Some(DiskChange::Unreadable(fault)) => {
            let known = issues.rows.iter().any(|row| row.file == Some(note.file()));
            let words = format!("{}: {}", loaded.file_label(note), fault.cause());
            Some((words, usize::from(!known)))
        }
        _ => None,
    });
    let count = issues.files + stopped.as_ref().map_or(0, |(_, more)| *more);
    if issues.rows.is_empty() && stopped.is_none() {
        return None;
    }
    let c = colors().result;
    let (icon, color) = match issues.unreadable || stopped.is_some() {
        true => (icons::ERROR, c.error),
        false => (icons::WARN, c.warning),
    };
    let lock = library.page_locked().map(str::to_owned);
    let words = crate::design::count(count, "file needs fixing", "files need fixing");
    Some(kit::MenuButton::details(
        "library-issues",
        kit::status_link("library-issues-link", kit::Status::new(icon, words, color)),
        issues_menu(issues, stopped.map(|(words, _)| words), lock, cx),
    ))
}

pub(super) fn render(
    root: &mut SplatRoot,
    index: Option<&Arc<ContentIndex>>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (library, campaigns) = (&root.app.library, &root.app.campaigns);
    let locked = library.page_locked();
    let total = library.total();
    let no_campaign = campaigns.active_id().is_none();
    let blocked = library.new_entry_blocked(campaigns);
    let packages = kit::clicked(cx, |root| root.app.library.toggle_package_form());
    let manage = "Manage packages…";
    let scope = library.loaded.is_some();
    let scope = scope.then(|| super::list::scope_menu(root, cx));
    let header = kit::Header::new("Library")
        .scope(scope, super::SCOPE_WIDTH, window)
        .count((total > 0).then(|| crate::design::count(total, "entry", "entries")))
        .status(issues(root, index, cx))
        .main(
            kit::Button::secondary("library-new", "New entry")
                .opens_form()
                .icon(icons::ADD)
                .blocked(blocked)
                .on_click(kit::clicked(cx, super::new_item)),
        );
    // With no campaign, a package is the next step. An edit must not move the act.
    let header = if no_campaign {
        let packages = kit::Button::quiet("library-packages", manage).on_click(packages);
        header.quiet(packages.blocked(locked))
    } else {
        let packages = kit::MenuItem::keyed("packages", manage).on_click(packages);
        header.more(packages.blocked(locked))
    };
    header
        .draw(root.page_width(window, cx), window, cx)
        .into_any_element()
}

/// With no campaign, what the Library cannot do yet, and the way to one.
pub(super) fn campaign_first(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
    let campaigns = &root.app.campaigns;
    if campaigns.active_id().is_some() {
        return None;
    }
    let first = campaigns.all().is_empty();
    let help = match campaigns.modules().is_empty() {
        true => {
            "Open a campaign or add a package to create and copy entries. NPC notes need a campaign."
        }
        false => "Open a campaign to make NPC notes or use entries in a fight.",
    };
    let id = "library-no-campaign";
    let button = match first {
        true => kit::Button::secondary(id, "Create campaign").opens_form(),
        false => kit::Button::secondary(id, "Open a campaign"),
    };
    let button = button.on_click(cx.listener(move |root, _, window, cx| {
        if first {
            // The start page has the form.
            root.app.campaigns.focus_add();
            root.show_page(crate::Page::Encounters, cx);
        } else {
            kit::menu::open_popup("active-campaign", window, cx);
        }
    }));
    let column = kit::v_flex().items_start().gap(L);
    Some(column.child(kit::body_text(help)).child(button))
}
