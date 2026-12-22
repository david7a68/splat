use super::super::settings::campaign_list::id;
use crate::SettingsForm;
use crate::campaign_content::{APPLY_HINT, CampaignContent, PackageRow};
use crate::gui::SplatRoot;
use crate::gui::kit::{
    self, Button, Checkbox, Message, Pane, Row, Section, TextField, Tone, WithTooltip as _,
};
use crate::gui::theme::{Density, M, S, SPLITTER_WIDTH, Type, XS, colors};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px, relative,
};
use std::{ops::Range, rc::Rc};
use uuid::Uuid;

#[derive(Default)]
pub struct State {
    pub(crate) focus_session_folder: bool,
    issues_open: Option<bool>,
    changes: kit::KeyList,
    held_changes: kit::KeyList,
    packages: kit::KeyList,
    entries: kit::KeyList,
    entries_index: kit::KeptIndex,
}

pub(super) fn save_key(root: &mut SplatRoot) {
    if owns_save(root) {
        root.app.campaign_content.save_now();
    }
}

fn owns_save(root: &SplatRoot) -> bool {
    let dirty = root.app.campaign_content.dirty();
    let form = [(SettingsForm::Packages, dirty)];
    root.pages.save.owner(form).is_some()
}

fn content(root: &mut SplatRoot) -> &mut CampaignContent {
    &mut root.app.campaign_content
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::title::Reload>) {
    let app = &mut root.app;
    let drafts = app.recovery.drafts_mut();
    let packages = &mut app.campaign_content;
    let Some(active) = packages.prepare(&root.ctx, &app.campaigns, drafts) else {
        let words = kit::body_text("Select a campaign first.");
        return (words.into_any_element(), None);
    };
    let scope = kit::UndoScope::new("campaign-content");
    let (save, loading) = (packages.save_state(), packages.loading());
    let reload = |root: &mut SplatRoot| {
        let app = &mut root.app;
        app.campaign_content.reload(&root.ctx, &app.campaigns);
        app.lookup.check_files();
    };
    let mut faults = kit::v_flex();
    if matches!(active.path.try_exists(), Ok(false)) {
        faults = faults.child(missing_folder(&active, cx));
    } else if let Some(words) = root.app.campaign_content.error() {
        let mut message = Message::new(Tone::Error, words.to_owned());
        if words.contains("Campaign.md is missing") {
            let owner = active.clone();
            let write = kit::clicked(cx, move |root| {
                let app = &mut root.app;
                let packages = &mut app.campaign_content;
                packages.write_campaign_now(&mut app.campaigns, &owner);
            });
            let button = match root.app.campaigns.holds_manifest(active.id) {
                true => Button::secondary("content-write-campaign", "Write Campaign.md again")
                    .hint("Writes the copy that Splat last read"),
                false => Button::secondary("content-write-campaign", "Write a new Campaign.md")
                    .hint("Splat has no copy. The new file has the default packages."),
            };
            message = message.action(button.on_click(write));
        } else {
            let file = active.path.join("Campaign.md");
            if file.is_file() {
                let file = crate::requests::LibraryRepair::file(file);
                let repair = Button::secondary("content-repair", "Repair Campaign.md in Library");
                let open = kit::clicked(cx, move |root| root.app.repair(file.clone()));
                message = message.action(repair.on_click(open));
            }
            if save.is_none() {
                let again = Button::secondary("content-retry", "Try again");
                message = message.action(again.on_click(kit::clicked(cx, reload)));
            }
        }
        faults = faults.child(message);
    }
    let check = root.app.campaign_content.review.failure.clone();
    faults = faults.children(check.map(|words| Message::new(Tone::Error, words)));
    faults = match loading {
        true => faults.child(kit::secondary_text("Loading…")),
        false => faults
            .children(review(root, window, cx))
            .children(issues(root, cx)),
    };
    let room = kit::FormLayout::new(root.page_width(window, cx)).room();
    let lists_show = save.is_some() && !loading;
    let limit = if lists_show { 0.72 } else { 1.0 };
    let faults = kit::scroll::scroll_column("content-checks", faults.w(room)).fit();
    let faults = kit::v_flex()
        .max_h(relative(limit))
        .flex_none()
        .child(faults);
    let mut pane = Pane::form("campaign-content", &scope).fixed();
    if let Some(save) = &save {
        let bar = kit::SaveBar::new("content", "Save selections", save)
            .key(owns_save(root) && save.can_save())
            .on_save(kit::clicked(cx, |root| content(root).save_now()))
            .on_discard(kit::clicked(cx, |root| content(root).discard_choices()));
        let keys = super::super::save::scope(SettingsForm::Packages);
        pane = pane.header(div().key_context(keys).child(bar));
    }
    pane = pane.child(faults);
    if lists_show {
        pane = pane.child(kit::rule()).child(lists(root, room, window, cx));
    }
    let body = div()
        .id("campaign-content-keys")
        .key_context("CampaignPackages")
        .size_full()
        .child(pane.messages(messages(root, &scope, cx)))
        .into_any_element();
    let reload = save.map(|_| {
        let hint = "Read this campaign’s package choices and entries from disk again";
        let reload = kit::clicked(cx, reload);
        kit::title::Reload::new("content-reload", hint, None::<SharedString>, reload)
    });
    (body, reload)
}

fn missing_folder(
    active: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let (moved, folder) = (active.clone(), active.path.clone());
    let choose = kit::clicked(cx, move |root| {
        root.app.campaigns.start_edit(&moved, true);
        root.app.campaigns.browse_folder();
        root.app.set_campaign_tab(crate::CampaignTab::Link);
    });
    let create = kit::clicked(cx, move |root| {
        let app = &mut root.app;
        let packages = &mut app.campaign_content;
        packages.create_folder(&root.ctx, &app.campaigns, &folder);
    });
    Message::new(Tone::Warning, "The campaign folder is missing.")
        .detail(kit::secondary_text(active.path.display().to_string()))
        .action(
            Button::secondary("content-choose-folder", "Choose the new folder…").on_click(choose),
        )
        .action(Button::quiet("content-create-folder", "Create campaign folder").on_click(create))
}

/// The results, then the chosen packages that Splat cannot find.
fn messages(root: &SplatRoot, scope: &kit::UndoScope, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let (packages, campaigns) = (&root.app.campaign_content, &root.app.campaigns);
    let error = packages.save_error();
    let error = error.map(|words| Message::new(Tone::Error, words.to_owned()).into_any_element());
    let mut lines: Vec<_> = error.into_iter().collect();
    let acts = packages.acts.newest_first();
    lines.extend(kit::acts("packages", scope, acts, cx, content, |page| {
        &mut page.acts
    }));
    lines.extend(kit::acts(
        "registration",
        scope,
        campaigns.packages.newest_first(),
        cx,
        |root| &mut root.app.campaigns,
        |campaigns| &mut campaigns.packages,
    ));
    let find = |root: &mut SplatRoot, at, folder: &std::path::Path| {
        let app = &mut root.app;
        app.campaign_content.find(&mut app.campaigns, at, folder);
    };
    for missing in packages.missing(campaigns) {
        let at = missing.index;
        let mut line = Message::new(Tone::Warning, missing.words);
        if let Some((label, folder)) = missing.suggested {
            line = line.action(
                Button::secondary(("restore", at), label)
                    .on_click(kit::clicked(cx, move |root| find(root, at, &folder))),
            );
        }
        let browse = kit::clicked(cx, move |root| {
            if let Some(folder) = crate::hermetic::pick_folder_from(missing.parent.as_deref()) {
                find(root, at, &folder);
            }
        });
        let remove = kit::clicked(cx, move |root| {
            let app = &mut root.app;
            app.campaign_content.remove(&app.campaigns, at);
        });
        let dirty = packages.dirty();
        let wait = dirty.then_some("Save or discard package selections first.");
        let details = kit::QuietSection::new(("package-details", at), "Technical details");
        line = line
            .action(Button::secondary(("find", at), "Find the folder…").on_click(browse))
            .action(
                Button::destructive(("remove", at), "Remove from this campaign")
                    .blocked(wait)
                    .on_click(remove),
            )
            .detail(details.child(kit::secondary_text(missing.reference)));
        lines.push(line.into_any_element());
    }
    lines
}

fn review(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let packages = &root.app.campaign_content;
    if packages.applying() {
        let words = kit::body_text("Applying changes to the campaign package…");
        return Some(words.into_any_element());
    }
    let review = &packages.review;
    let (total, available) = (review.rows.len(), review.available());
    if total == 0 {
        return None;
    }
    let title = kit::Heading::Section("Campaign package: changes to review");
    let mut section = kit::v_flex().gap(XS).pb(S).child(kit::heading(title, true));
    if available > 0 {
        section = section.child(kit::help(APPLY_HINT));
    }
    if available > 1 {
        let actions = [(true, "Select all"), (false, "Clear all")].map(|(chosen, label)| {
            Button::quiet(("content-review-all", usize::from(chosen)), label)
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    content(root).review.choose_all(chosen)
                }))
        });
        section = section.child(kit::button::flush_line(actions));
    }
    // Apply stays in view below the lists.
    let height = window.viewport_size().height;
    let (most, least) = match available == 0 || available == total {
        true => (height * 0.34, height * 0.34),
        false => (height * 0.22, height * 0.12),
    };
    if available > 0 {
        section = section.child(changes(root, 0..available, most, cx));
    }
    if available < total {
        let held = format!("Not available ({})", total - available);
        section = section
            .child(kit::text::group_label(held, 0))
            .child(held_changes(root, available..total, least, cx));
    }
    if available == 0 {
        let words = "Resolve the issues above before applying these changes.";
        return Some(section.child(kit::help(words)).into_any_element());
    }
    let packages = &root.app.campaign_content;
    let review = &packages.review;
    let chosen = review.rows.iter().filter(|change| review.chosen(change));
    let label = match chosen.count() {
        0 => "Apply changes".to_owned(),
        count => format!("Apply {}", crate::design::count(count, "change", "changes")),
    };
    let wait = packages.apply_blocked();
    let apply = Button::secondary("content-review-apply", label)
        .density(Density::Read)
        .hint(APPLY_HINT)
        .blocked(wait)
        .on_click(kit::clicked(cx, |root| {
            let app = &mut root.app;
            app.campaign_content
                .apply_changes(&root.ctx, &app.campaigns);
        }));
    let words = wait.unwrap_or("Saving selections leaves these changes for review.");
    let line = kit::button::toolbar(apply).flex_wrap();
    Some(
        section
            .child(line.child(kit::help(words)))
            .into_any_element(),
    )
}

fn changes(
    root: &mut SplatRoot,
    rows: Range<usize>,
    room: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let toggle = |root: &mut SplatRoot, at: usize| {
        let review = &mut content(root).review;
        if let Some(change) = review.rows.get(at) {
            let (key, chosen) = (change.key.clone(), review.chosen(change));
            review.choose(&key, !chosen);
        }
    };
    let height = Density::Scan.row();
    let keys = kit::Keys::new(
        rows.len(),
        (room / height) as usize,
        |root: &mut SplatRoot| &mut root.pages.campaigns.changes,
        move |root, at, _, cx| {
            toggle(root, at);
            cx.notify();
        },
    );
    let draw = move |root: &mut SplatRoot, at: usize, _: &mut Window, cx: &mut Context<_>| {
        let review = &root.app.campaign_content.review;
        let change = review.rows.get(at)?;
        let (words, path) = review.words(change);
        let name = path.map_or(words.clone(), |path| format!("{words} · {path}"));
        let check = Checkbox::new(("content-review", at), "", review.chosen(change))
            .name(format!("Apply {}", change.name))
            .on_click(cx.listener(move |root, _, _, cx| {
                cx.stop_propagation();
                toggle(root, at);
                cx.notify();
            }));
        let c = colors();
        let title = kit::text::one_line(Type::Body, c.text, words)
            .min_w_0()
            .id(("content-review-words", at))
            .with_tooltip(name.clone());
        let path = path.map(|path| {
            kit::text::path_line(Type::Small, c.muted, path.to_owned()).min_w(relative(0.3))
        });
        let row = Row::new(("content-review-row", at), name);
        Some(row.child(check).child(title).children(path))
    };
    keys.list(
        "content-changes",
        "Changes to review",
        root,
        height,
        draw,
        cx,
    )
}

fn held_changes(
    root: &mut SplatRoot,
    rows: Range<usize>,
    room: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (first, height) = (rows.start, Density::Glance.row());
    let keys = kit::Keys::new(
        rows.len(),
        (room / height) as usize,
        |root: &mut SplatRoot| &mut root.pages.campaigns.held_changes,
        move |root, at, _, cx| open_change(root, first + at, cx),
    );
    let draw = move |root: &mut SplatRoot, at: usize, _: &mut Window, cx: &mut Context<_>| {
        let at = first + at;
        let change = root.app.campaign_content.review.rows.get(at)?;
        let reason = format!("On hold · {}", change.blocked.as_deref()?);
        let open = change.review_file.as_ref().map(|(_, path)| {
            Button::quiet(("content-review-open", at), "Open in Library")
                .density(Density::Read)
                .name(format!("Open {path} in Library"))
                .blocked(root.app.library.page_locked())
                .on_click(cx.listener(move |root, _, _, cx| {
                    cx.stop_propagation();
                    open_change(root, at, cx);
                }))
        });
        let spoken = format!("{} · {reason}", change.name);
        let words = kit::list::two_lines(
            kit::list::title(change.name.clone(), false, &[]),
            kit::text::one_line(Type::Small, colors().muted, reason.clone())
                .id(("content-review-reason", at))
                .with_tooltip(reason),
        );
        let row = Row::new(("content-review-row", at), spoken);
        let words = words.max_w(crate::gui::theme::READER_MEASURE);
        Some(row.child(words).children(open))
    };
    let name = "Changes that are not available";
    keys.list("content-held-changes", name, root, height, draw, cx)
}

fn open_change(root: &mut SplatRoot, at: usize, cx: &mut Context<SplatRoot>) {
    let change = root.app.campaign_content.review.rows.get(at);
    let file = change.and_then(|change| change.review_file.clone());
    let library = &mut root.app.library;
    let Some((id, path)) = file.filter(|_| library.page_locked().is_none()) else {
        return;
    };
    library.show_campaign_entries();
    let file = crate::lookup::EntryFile {
        folder: crate::lookup::Folder::Campaign,
        id,
        path,
        heading: None,
    };
    library.read_file(file, root.app.campaigns.active_id());
    root.show_page(crate::Page::Library, cx);
}

fn issues(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let app = &mut root.app;
    let issues = app.campaign_content.issues(&app.campaigns)?;
    let open = root.pages.campaigns.issues_open.unwrap_or(issues.open);
    let mut section = Section::new("content-issues", issues.heading.clone(), open)
        .warning()
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            root.pages.campaigns.issues_open = Some(*open);
        }));
    if !open {
        return Some(section.into_any_element());
    }
    for (at, issue) in issues.rows.iter().enumerate() {
        let mut message = Message::new(Tone::Warning, issue.words.clone());
        if issue.choose_rules {
            let choose = kit::clicked(cx, |root| {
                root.app.set_campaign_tab(crate::CampaignTab::RunSettings)
            });
            let button =
                Button::secondary(("content-choose-rules", at), "Choose in Rules and runs");
            message = message.action(button.on_click(choose));
        }
        for (index, (label, repair)) in issue.repairs.iter().cloned().enumerate() {
            let id = SharedString::from(format!("content-repair-{at}-{index}"));
            let open = kit::clicked(cx, move |root| root.app.repair(repair.clone()));
            message = message.action(Button::secondary(id, label).on_click(open));
        }
        section = section.child(message);
    }
    if !issues.affected.is_empty() {
        let mut row = kit::wrapping_row().gap(S);
        row = row.child(kit::secondary_text("Affected encounters"));
        for (entry, name) in issues.affected.iter().cloned() {
            let link = kit::Link::new(id("content-open-affected", entry), format!("Open {name}"));
            row = row
                .child(link.on_click(kit::clicked(cx, move |root| root.app.open_in_lookup(entry))));
        }
        section = section.child(row);
    }
    Some(section.into_any_element())
}

const NEEDED_ROW: &str = "needed";

fn lists(
    root: &mut SplatRoot,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let rows = Rc::new(root.app.campaign_content.package_rows());
    let open = root.app.campaign_content.module;
    let ids = rows
        .iter()
        .map(|row| SharedString::from(row.id.to_string()));
    let index = Rc::new(kit::RowIndex::new(ids.chain([NEEDED_ROW.into()]).map(Some)));
    let shown = Rc::clone(&rows);
    let keys = kit::Keys::new(
        rows.len() + 1,
        rows.len() + 1,
        |root: &mut SplatRoot| &mut root.pages.campaigns.packages,
        move |root: &mut SplatRoot, at, _, cx| {
            content(root).module = shown.get(at).map(|row| row.id);
            root.pages.campaigns.entries.reset();
            cx.notify();
        },
    )
    .start_at(Some(
        open.map_or_else(|| NEEDED_ROW.into(), |id| id.to_string()),
    ))
    .row_menus(
        move |_| Rc::clone(&index),
        |id| id.parse::<Uuid>().ok(),
        |root, id| {
            let rows = root.app.campaign_content.package_rows();
            let row = rows.into_iter().find(|row| row.id == id);
            let command = |row: PackageRow| {
                let verb = if row.checked { "Stop using" } else { "Use" };
                kit::RowCommand::menu(
                    format!("{verb} {}", row.name),
                    move |root: &mut SplatRoot, _, cx| {
                        content(root).toggle_package(id, !row.checked);
                        cx.notify();
                    },
                )
            };
            row.map(command).into_iter().collect()
        },
    );
    let height = Density::Glance.row() + XS;
    let mut items = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let (package, checked, selected) = (row.id, row.checked, open == Some(row.id));
        let detail = row.detail();
        let what = match checked {
            true => format!("Stop using {}.", row.name),
            false => "Choose the whole package, including future additions.".to_owned(),
        };
        let check = Checkbox::new(id("content-use", package), "", checked)
            .name(format!("Use {}", row.name))
            .mixed(row.mixed())
            .hint(format!("{detail}. {what}"))
            .on_click(cx.listener(move |root, _, _, cx| {
                cx.stop_propagation();
                content(root).toggle_package(package, !checked);
                cx.notify();
            }));
        let label = kit::list::two_lines(
            kit::list::title(row.name.clone(), selected, &[]),
            kit::text::one_line(Type::Small, colors().muted, detail.clone()),
        );
        let line = kit::h_flex()
            .w_full()
            .gap(XS)
            .child(kit::row_control(div().flex_none().child(check)))
            .child(label.flex_initial());
        let spoken = format!("{} · {detail}", row.name);
        items.push(
            Row::new(id("content-package", package), spoken)
                .bind(&keys, at, cx.weak_entity())
                .height(height)
                .selected(selected)
                .child(line)
                .into_any_element(),
        );
    }
    let needed = root.app.campaign_content.needed_count();
    let needed = crate::design::count(needed, "entry", "entries");
    let needed = kit::two_line_row(
        "content-needed",
        "Included automatically",
        needed,
        open.is_none(),
    )
    .bind(&keys, rows.len(), cx.weak_entity())
    .height(height);
    items.push(
        kit::v_flex()
            .child(kit::rule())
            .child(needed)
            .into_any_element(),
    );
    let packages = keys.column("content-packages", "Packages", root, items, window, cx);
    let add = Button::quiet("content-add-package", "Add package…")
        .blocked(root.app.library.page_locked())
        .density(Density::Read)
        .hint("Opens Manage packages in the Library")
        .on_click(cx.listener(|root, _, _, cx| {
            let library = &mut root.app.library;
            if library.page_locked().is_none() {
                library.open_package_form(crate::library::PackageFocus::Folder);
                root.show_page(crate::Page::Library, cx);
            }
        }));
    let title = kit::wrapping_row().justify_between();
    let left = kit::v_flex()
        .gap(XS)
        .child(
            title
                .child(kit::text::group_label("Packages", 0))
                .child(add),
        )
        .child(packages);
    let column = kit::EdgeColumn::new(
        kit::edge::PACKAGES,
        kit::edge::Side::Left,
        px(236.0),
        px(180.0)..=px(420.0),
    );
    let width = room - column.width(room, cx) - M;
    let selected = rows.iter().find(|row| open == Some(row.id));
    let shown_entries = div()
        .relative()
        .size_full()
        .child(kit::layer::body_height_start(M))
        .child(entries(root, selected, width, cx))
        .child(kit::layer::room_end());
    let left = div()
        .size_full()
        .pr(SPLITTER_WIDTH / 2.0)
        .child(kit::scroll::scroll_column("package-list-scroll", left));
    let right = div().flex_1().min_w_0().h_full();
    let right = right.child(kit::KeyList::menu_room(shown_entries));
    kit::flex_row()
        .key_context(super::super::save::scope(SettingsForm::Packages))
        .w_full()
        .flex_1()
        .min_h_0()
        .gap(M)
        .pt(XS)
        .child(column.render(room, left, window, cx))
        .child(right)
        .into_any_element()
}

/// The open package: what the campaign uses of it, and the choices for the whole.
fn package_head(row: &PackageRow, found: Option<usize>, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let package = row.id;
    let state = match (row.total, row.checked, row.chosen) {
        (0, true, _) => "No entries yet. Future additions included.",
        (_, true, _) => "Whole package, including future additions",
        (_, _, true) => "Current choices only",
        _ if row.required > 0 => "Required entries only",
        _ => "Not used",
    };
    let choose = Button::secondary("content-choose-all", "Choose whole package")
        .density(Density::Read)
        .hint("Every entry, including future additions")
        .on_click(kit::clicked(cx, move |root| {
            content(root).toggle_package(package, true)
        }));
    let clear = Button::quiet("content-choose-none", "Clear whole package")
        .density(Density::Read)
        .blocked((!row.chosen).then_some("Nothing here is chosen."))
        .on_click(kit::clicked(cx, move |root| {
            content(root).toggle_package(package, false)
        }));
    let found = found.map(|count| format!("{count} of {} match", row.total));
    list_head(row.name.clone(), row.total)
        .child(kit::secondary_text(state))
        .children(found.map(kit::secondary_text))
        .children((!row.checked).then_some(choose))
        .child(clear)
}

fn list_head(name: String, total: usize) -> gpui::Div {
    kit::wrapping_row()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::text::group_label(name, total))
}

fn entries(
    root: &mut SplatRoot,
    selected: Option<&PackageRow>,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let ids = root.app.campaign_content.entry_ids();
    let search = root.app.campaign_content.search.clone();
    let package = selected.map(|row| row.id);
    let height = match package {
        Some(_) => Density::Scan.row(),
        None => Density::Glance.row() + XS,
    };
    let (head, total, find, list_name, empty) = match selected {
        Some(row) => (
            package_head(row, (!search.is_empty()).then_some(ids.len()), cx),
            row.total,
            "Find an entry in this package",
            "Entries in this package",
            "No entries yet.",
        ),
        None => {
            let needed = root.app.campaign_content.needed_count();
            (
                list_head("Included automatically".into(), needed),
                needed,
                "Find a needed entry",
                "Needed entries",
                "No other entries are needed.",
            )
        }
    };
    let index = root.pages.campaigns.entries_index.of(&ids, |ids| {
        let ids = ids.iter().map(|id| Some(id.to_string().into()));
        ids.collect()
    });
    let open = |id: Uuid| {
        move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
            root.app.open_in_lookup(id);
            cx.notify();
        }
    };
    let (acted, toggled) = (ids.clone(), ids.clone());
    let mut keys = kit::Keys::new(
        ids.len(),
        root.pages.campaigns.entries.page(height, 1),
        |root: &mut SplatRoot| &mut root.pages.campaigns.entries,
        move |root: &mut SplatRoot, at, window, cx| {
            if let Some(&entry) = acted.get(at) {
                open(entry)(root, window, cx);
            }
        },
    );
    if let Some(package) = package {
        keys = keys.toggle_on_space(move |root, at, _, cx| {
            let packages = content(root);
            if let Some(&id) = toggled.get(at)
                && let Some(entry) = packages.entry_row(id)
            {
                packages.toggle_entry(package, id, !entry.checked);
                cx.notify();
            }
        });
    }
    let keys = keys.row_menus(
        move |_| index.clone(),
        |id| id.parse().ok(),
        move |root, entry| {
            if package.is_some() {
                let beside = kit::RowAction::Beside;
                return vec![kit::RowCommand::keyed(
                    beside,
                    "Open in Lookup",
                    open(entry),
                )];
            }
            let users = root.app.campaign_content.needed_users(entry).into_iter();
            let users =
                users.map(|(id, name)| kit::RowCommand::menu(format!("Open {name}"), open(id)));
            users.collect()
        },
    );
    let owner = package
        .or(root.app.campaigns.active_id())
        .unwrap_or_default();
    let field = id("entry_search", owner);
    let clear = ElementId::NamedChild(std::sync::Arc::new(field.clone()), "clear".into());
    let typed = |root: &mut SplatRoot, words: &str| {
        content(root).search = words.to_owned();
        root.pages.campaigns.entries.reset();
    };
    let field = TextField::search_for(field, search, find, "Find entries…", cx, typed)
        .clearable(clear, "Clear package search");
    let column = kit::v_flex()
        .gap(XS)
        .size_full()
        .min_h_0()
        .child(head)
        .child(keys.field(field, cx));
    if ids.is_empty() {
        let words = match total {
            0 => empty.to_owned(),
            _ => crate::design::no_matches("entries"),
        };
        return column.child(kit::help(words)).into_any_element();
    }
    let row_keys = keys.clone();
    let show_source = width >= crate::gui::theme::LIST_MEASURE;
    let width = width.min(crate::gui::theme::READER_MEASURE * 2.0);
    let draw = move |root: &mut SplatRoot, at: usize, _: &mut Window, cx: &mut Context<_>| {
        let entry = ids[at];
        let row = root.app.campaign_content.entry_row(entry)?;
        let required = row.needed.is_some();
        let parts = [Some(row.subtitle), row.needed.clone()];
        let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
        let detail = parts.collect::<Vec<_>>().join(" · ");
        let active = row_keys.active(root) == Some(at);
        let Some(package) = package else {
            let needed = id("content-needed-row", entry);
            return Some(
                kit::two_line_row(needed, row.name, detail, active)
                    .bind(&row_keys, at, cx.weak_entity())
                    .height(height),
            );
        };
        let locked = row.needed;
        let locked = locked.map(|why| format!("{} is {why}, so it stays selected.", row.name));
        let click = row_keys.clone();
        let check = Checkbox::new(id("content-entry", entry), "", row.checked)
            .name(format!("Use {}", row.name))
            .blocked(locked)
            .on_click(cx.listener(move |root, _, window, cx| {
                cx.stop_propagation();
                click.track_active(root, at);
                content(root).toggle_entry(package, entry, !row.checked);
                root.pages.campaigns.entries.focus(window, cx);
                cx.notify();
            }));
        let c = colors();
        let title = kit::text::one_line(Type::Body, c.text, row.name.clone())
            .min_w_0()
            .when(required, |title| {
                let share = if show_source { 0.4 } else { 0.6 };
                title.flex_shrink_0().max_w(relative(share))
            })
            .id(id("content-entry-title", entry))
            .with_tooltip(row.name.clone());
        let subtitle = kit::text::one_line(Type::Small, c.muted, detail.clone())
            .min_w_0()
            .id(id("content-entry-subtitle", entry))
            .with_tooltip(detail);
        let path = show_source.then(|| {
            let path = kit::text::path_line(Type::Small, c.muted, row.path.clone())
                .ml_auto()
                .min_w(width / 3.)
                .max_w(width * 0.6)
                .id(id("content-entry-file", entry))
                .with_tooltip(row.path);
            kit::target(path, format!("id:content-entry-file-{entry}"))
        });
        let words = kit::h_flex()
            .gap(S)
            .flex_1()
            .min_w_0()
            .max_w(width)
            .child(title)
            .child(subtitle)
            .children(path);
        Some(
            Row::new(id("content-entry-name", entry), row.name)
                .height(height)
                .bind(&row_keys, at, cx.weak_entity())
                .selected(active)
                .child(check)
                .child(words),
        )
    };
    let rows = kit::virtual_list::visible_rows(cx, draw);
    let list = keys.fill(id("package_entries", owner), list_name, root, rows, cx);
    column
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}
