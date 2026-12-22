//! The title line of the Library: its acts, and the menu of the files to fix.
use crate::gui::theme::{Density, READER_MEASURE, S, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{DiskChange, Issues, Scope};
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
            let mut action = kit::link(id, issue.words.clone()).small().wrap();
            if issue.full != issue.words {
                action = action.hint(issue.full.clone());
            }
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
) -> Option<kit::Popover> {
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
    let lock = library
        .edit_blocker()
        .filter(|_| library.disk.is_none())
        .or_else(|| library.page_locked().map(str::to_owned));
    let words = crate::design::count(count, "file needs fixing", "files need fixing");
    Some(kit::Popover::on_status(
        "library-issues",
        kit::status_link("library-issues-link", kit::Status::new(icon, words, color)),
        issues_menu(issues, stopped.map(|(words, _)| words), lock, cx),
    ))
}

pub(super) fn render(
    root: &mut SplatRoot,
    index: Option<&Arc<ContentIndex>>,
    width: f32,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (library, campaigns) = (&root.app.library, &root.app.campaigns);
    let locked = library.page_locked();
    let total = library.total();
    let no_campaign = campaigns.active_id().is_none();
    let blocked = library.new_entry_blocked(campaigns);
    let mut actions = Vec::new();
    // An empty campaign shows its own New entry.
    if library.view.scope != Scope::Campaign || total > 0 {
        actions.push(
            kit::Button::secondary("library-new", "New entry")
                .opens_form()
                .icon(icons::ADD)
                .blocked(blocked)
                .on_click(kit::clicked(cx, super::new_item))
                .into(),
        );
    }
    actions.push(
        kit::Button::quiet("library-packages", "Manage packages…")
            .blocked(locked)
            .on_click(kit::clicked(cx, |root| {
                root.app.library.toggle_package_form();
            }))
            .into(),
    );
    if no_campaign && blocked.is_some() {
        actions.reverse();
    }
    actions.extend(issues(root, index, cx).map(Into::into));
    let reload = kit::title::Reload::new(
        "library-reload",
        "Read entries and packages from disk again",
        locked.map(str::to_owned),
        kit::clicked(cx, |root| {
            root.app.library.reload(&root.ctx, &root.app.campaigns);
        }),
    );
    let context = (total > 0 && width >= f32::from(READER_MEASURE))
        .then(|| crate::design::count(total, "entry", "entries").into());
    let column = kit::title::with_reload("Library", context, actions, Some(reload));
    if !no_campaign {
        return column.into_any_element();
    }
    let action = match campaigns.all().is_empty() {
        true => "Add campaign",
        false => "Open a campaign",
    };
    let help = match campaigns.modules().is_empty() {
        true => {
            "Open a campaign or add a package to create and copy entries. NPC notes need a campaign."
        }
        false => "Open a campaign to make NPC notes or use entries in a fight.",
    };
    let button = kit::Button::quiet("library-no-campaign", action)
        .density(Density::Read)
        .on_click(cx.listener(|root, _, window, cx| {
            if root.app.campaigns.all().is_empty() {
                root.app.library.wants_settings = true;
                cx.notify();
            } else {
                kit::menu::open_popup("active-campaign", window, cx);
            }
        }));
    column
        .child(
            kit::wrapping_row()
                .gap(S)
                .pb(S)
                .child(kit::secondary_text(crate::Page::Library.purpose()))
                .child(kit::secondary_text(help))
                .child(kit::button::line([button])),
        )
        .into_any_element()
}
