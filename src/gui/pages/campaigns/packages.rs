use super::super::settings::campaign_list::{self, RestorePath, id};
use crate::campaign_content::{CampaignContent, EntryIds, Found, PackageRow};
use crate::design::grouped_number;
use crate::gui::SplatRoot;
use crate::gui::kit::{
    self, Button, Checkbox, Message, Pane, Row, Section, TextField, Tone, WithTooltip as _,
};
use crate::gui::theme::{Density, M, S, SPLITTER_WIDTH, Type, XS, colors};
use crate::library::Section as Kind;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px, relative,
};
use splat::character::campaign_package::Proposal;
use std::{ops::Range, rc::Rc, sync::Arc};
use uuid::Uuid;

#[derive(Default)]
pub struct State {
    pub(crate) focus_session_folder: bool,
    /// The DM's choice, and its campaign.
    issues_open: Option<(Uuid, bool)>,
    changes: kit::KeyList,
    held_changes: kit::KeyList,
    /// The rows of the two lists above.
    change_ids: [kit::KeptIndex; 2],
    packages: kit::KeyList,
    entries: kit::KeyList,
}

const MEANS: &str =
    "Choose which packages this campaign can use. Search, fights and Lookup use this list.";

fn content(root: &mut SplatRoot) -> &mut CampaignContent {
    &mut root.app.campaign_content
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let app = &mut root.app;
    let drafts = app.recovery.drafts_mut();
    let packages = &mut app.campaign_content;
    let Some(active) = packages.prepare(&root.ctx, &mut app.campaigns, drafts) else {
        return kit::body_text("Select a campaign first.").into_any_element();
    };
    // The refusal of what was open before ends.
    let open = packages.module.unwrap_or_default();
    packages.acts.open(open);
    let (ready, loading) = (packages.ready(), packages.first_loading());
    let mut faults = kit::v_flex();
    if matches!(active.path.try_exists(), Ok(false)) {
        faults = faults.child(missing_folder(root, &active, cx));
    } else if let Some(error) = root.app.campaign_content.error() {
        let restore = error.can_restore_at_free_path();
        let choose = error.can_choose_folder();
        let path = RestorePath::of(&root.app.campaigns, active.id);
        let (words, write) = match &path {
            RestorePath::Occupied(path) if choose => {
                let mut words = crate::content_workspace::occupied_campaign_path(path);
                if !restore {
                    words.push('\n');
                    words.push_str(error.message());
                }
                (words, None)
            }
            RestorePath::Held(path) if restore => {
                let words = format!(
                    "{path} is missing. Choose the campaign folder or write the copy that Splat last read."
                );
                let write =
                    Button::secondary("content-write-campaign", format!("Write {path} again"))
                        .hint("Writes the copy that Splat last read");
                (words, Some(write))
            }
            RestorePath::New if restore => {
                let words = "The campaign file is missing. Choose the campaign folder or write a new file with the default packages.";
                let write = Button::secondary("content-write-campaign", "Write a new Campaign.md")
                    .hint("Splat has no copy. The new file has the default packages.");
                (words.to_owned(), Some(write))
            }
            _ if choose => {
                let name = match &path {
                    RestorePath::Held(path) => path.as_str(),
                    _ => "The campaign file",
                };
                let words = format!(
                    "{name} is missing. Choose the new folder or check the notes and try again.\n{}",
                    error.message()
                );
                (words, None)
            }
            _ => (error.message().to_owned(), None),
        };
        let tone = if restore { Tone::Warning } else { Tone::Error };
        let mut message = Message::new(tone, words);
        if choose {
            message = message.action(choose_folder(root, &active, cx));
        }
        if let Some(button) = write {
            let owner = active.clone();
            let write = kit::clicked(cx, move |root| {
                let app = &mut root.app;
                let packages = &mut app.campaign_content;
                packages.write_campaign_now(&mut app.campaigns, &owner);
            });
            message = message.action(button.on_click(write));
        } else {
            if let Some(fault) = error.repair() {
                let (id, path) = (active.id, fault.path.clone());
                let repair =
                    Button::secondary("content-repair", format!("Repair {path} in Library"));
                let open = cx.listener(move |root, _, _, cx| {
                    root.app.library.repair_campaign(id, path.clone());
                    root.show_page(crate::Page::Library, cx);
                });
                message = message.action(repair.on_click(open));
            }
            if !ready {
                let again = Button::secondary("content-retry", "Try again");
                message = message.action(again.on_click(kit::clicked(cx, |root| {
                    let app = &mut root.app;
                    app.campaign_content.reload(&root.ctx, &app.campaigns);
                    app.campaigns.check_names();
                    app.sessions.check_files();
                    app.lookup.check_files();
                })));
            }
        }
        // The buttons on the line of the words are taller than it. The scroll area cuts at its top.
        faults = faults.child(div().pt(S).child(message));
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
    let limit = if ready { 0.72 } else { 1.0 };
    let faults = kit::scroll::scroll_column("content-checks", faults.w(room))
        .fit()
        .on_page();
    let faults = kit::v_flex()
        .max_h(relative(limit))
        .flex_none()
        .child(faults);
    let mut pane = Pane::new("campaign-content").fixed();
    if ready {
        pane = pane.header(kit::help(MEANS));
    }
    pane = pane.child(faults);
    if ready {
        pane = pane.child(lists(root, room, window, cx));
    }
    div()
        .id("campaign-content-keys")
        .key_context("CampaignPackages")
        .size_full()
        .child(pane.messages(messages(root, cx)))
        .into_any_element()
}

/// The main act of the page: a package comes from the Library’s form.
pub(crate) fn add_package(root: &SplatRoot, cx: &Context<SplatRoot>) -> Button {
    Button::secondary("content-add-package", "Add package…")
        .icon(crate::gui::icons::ADD)
        .blocked(root.app.library.page_locked())
        .hint("Opens Manage packages in the Library")
        .on_click(cx.listener(|root, _, _, cx| {
            let library = &mut root.app.library;
            library.open_package_form(crate::library::PackageFocus::Folder);
            root.app.show_form_on(crate::Page::Library);
            root.show_page(crate::Page::Library, cx);
        }))
}

fn choose_folder(
    root: &SplatRoot,
    active: &crate::persistence::Campaign,
    cx: &Context<SplatRoot>,
) -> Button {
    let owner = active.id;
    let choose = kit::clicked(cx, move |root| {
        if campaign_list::find_folder(root, owner) {
            root.app.set_campaign_tab(crate::CampaignTab::Link);
        }
    });
    Button::secondary("content-choose-folder", "Choose the new folder…")
        .blocked(campaign_list::list_lock(root))
        .on_click(choose)
}

fn missing_folder(
    root: &SplatRoot,
    active: &crate::persistence::Campaign,
    cx: &Context<SplatRoot>,
) -> Message {
    let owner = active.clone();
    let create = kit::clicked(cx, move |root| {
        let app = &mut root.app;
        let packages = &mut app.campaign_content;
        packages.create_folder(&root.ctx, &app.campaigns, &owner);
    });
    Message::new(Tone::Warning, "The campaign folder is missing.")
        .detail(kit::secondary_text(active.path.display().to_string()))
        .action(choose_folder(root, active, cx))
        .confirm_action(
            Button::quiet(
                id("content-create-folder", active.id),
                "Create campaign folder",
            ),
            kit::MenuItem::new("Create empty folder")
                .detail("This will not restore your notes.")
                .on_click(create),
        )
}

/// The results, then the chosen packages that Splat cannot find.
fn messages(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let (packages, campaigns) = (&root.app.campaign_content, &root.app.campaigns);
    let acts = packages.acts.newest_first();
    let mut lines = kit::acts("packages", acts, cx, content, |page| &mut page.acts);
    lines.extend(kit::acts(
        "registration",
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
                    .of_line(missing.reference.clone())
                    .on_click(kit::clicked(cx, move |root| find(root, at, &folder))),
            );
        }
        let browse = kit::clicked(cx, move |root| {
            if let Some(folder) = crate::hermetic::pick_folder(missing.parent.as_deref()) {
                find(root, at, &folder);
            }
        });
        let remove = kit::clicked(cx, move |root| {
            let app = &mut root.app;
            app.campaign_content.remove(&app.campaigns, at);
        });
        let details = kit::QuietSection::new(("package-details", at), "Technical details");
        line = line
            .action(Button::secondary(("find", at), "Find the folder…").on_click(browse))
            .action(
                Button::destructive(("remove", at), "Remove from this campaign")
                    .of_line(missing.reference.clone())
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
    let title = "Campaign package: changes to review";
    let mut section = kit::v_flex()
        .gap(XS)
        .pb(S)
        .child(kit::heading(Type::Section, title, true));
    let (chosen, hint) = review.selection();
    if available > 0 {
        section = section.child(kit::help(hint.clone()));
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
    let label = match chosen {
        0 => "Apply changes".to_owned(),
        count => format!("Apply {}", crate::design::count(count, "change", "changes")),
    };
    let wait = packages.apply_blocked();
    let apply = Button::secondary("content-review-apply", label)
        .density(Density::Read)
        .hint(hint)
        .blocked(wait)
        .on_click(kit::clicked(cx, |root| {
            let app = &mut root.app;
            app.campaign_content
                .apply_changes(&root.ctx, &app.campaigns);
        }));
    let line = kit::button::toolbar(apply).flex_wrap();
    let line = line.children(wait.map(kit::help));
    Some(section.child(line).into_any_element())
}

/// A check of the packages can change the rows while the DM reads them.
fn change_index(root: &mut SplatRoot, held: bool, rows: &Range<usize>) -> Rc<kit::RowIndex> {
    let id = |change: &Proposal| Some(change.key.clone().into());
    let all = &root.app.campaign_content.review.rows;
    let index = &mut root.pages.campaigns.change_ids[usize::from(held)];
    index.of(all, |all| all[rows.clone()].iter().map(id).collect())
}

/// The row, its tick and its hint name the same proposed change.
fn change_label(
    review: &crate::campaign_content::Review,
    change: &Proposal,
    at: usize,
) -> (String, gpui::Div) {
    let (words, path) = review.words(change);
    let name = path
        .as_ref()
        .map_or_else(|| words.clone(), |path| format!("{words} · {path}"));
    let c = colors();
    let title = kit::text::one_line(Type::Body, c.text, words)
        .min_w_0()
        .when(path.is_some() && change.blocked.is_some(), |title| {
            title.flex_shrink_0().max_w(relative(0.55))
        })
        .id(("content-review-words", at))
        .with_tooltip(name.clone());
    let path =
        path.map(|path| kit::text::path_line(Type::Small, c.muted, path).min_w(relative(0.4)));
    let line = kit::h_flex().min_w_0().gap(S).child(title).children(path);
    (name, line)
}

fn changes(
    root: &mut SplatRoot,
    rows: Range<usize>,
    room: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let drawn = Arc::clone(&root.app.campaign_content.review.rows);
    let toggle = move |root: &mut SplatRoot, at: usize| {
        let (review, key) = (&mut content(root).review, &drawn[at].key);
        if let Some(change) = review.rows.iter().find(|change| change.key == *key) {
            let chosen = review.chosen(change);
            review.choose(key, !chosen);
        }
    };
    let act = toggle.clone();
    let (height, index) = (Density::Scan.row(), change_index(root, false, &rows));
    let keys = kit::Keys::new(
        rows.len(),
        (room / height) as usize,
        |root: &mut SplatRoot| &mut root.pages.campaigns.changes,
        move |_| Rc::clone(&index),
        move |root, at, _, cx| {
            act(root, at);
            cx.notify();
            true
        },
    )
    .open_words("Tick or untick this change for Apply");
    let draw = move |root: &mut SplatRoot, at: usize, _: &mut Window, cx: &mut Context<_>| {
        let review = &root.app.campaign_content.review;
        let change = review.rows.get(at)?;
        let (name, label) = change_label(review, change, at);
        let toggle = toggle.clone();
        let check = Checkbox::new(("content-review", at), "", review.chosen(change))
            .name(format!("Apply {name}"))
            .on_click(cx.listener(move |root, _, _, cx| {
                cx.stop_propagation();
                toggle(root, at);
                cx.notify();
            }));
        let row = Row::new(("content-review-row", at), name);
        Some(row.child(check).child(label.flex_1()))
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
    let index = change_index(root, true, &rows);
    let drawn = Arc::clone(&root.app.campaign_content.review.rows);
    let keys = kit::Keys::new(
        rows.len(),
        (room / height) as usize,
        |root: &mut SplatRoot| &mut root.pages.campaigns.held_changes,
        move |_| Rc::clone(&index),
        move |root, at, _, cx| {
            open_change(root, drawn[first + at].review_file.clone(), cx);
            true
        },
    )
    .open_words("Open the file in Library if available");
    let draw = move |root: &mut SplatRoot, at: usize, _: &mut Window, cx: &mut Context<_>| {
        let at = first + at;
        let review = &root.app.campaign_content.review;
        let change = review.rows.get(at)?;
        let reason = format!("On hold · {}", change.blocked.as_deref()?);
        let open = change.review_file.clone().map(|file| {
            let path = &file.1;
            Button::quiet(("content-review-open", at), "Open in Library")
                .density(Density::Read)
                .name(format!("Open {path} in Library"))
                .blocked(root.app.library.page_locked())
                .on_click(cx.listener(move |root, _, _, cx| {
                    cx.stop_propagation();
                    open_change(root, Some(file.clone()), cx);
                }))
        });
        let (name, title) = change_label(review, change, at);
        let spoken = format!("{name} · {reason}");
        let words = kit::list::two_lines(
            title,
            kit::text::one_line(Type::Small, colors().muted, reason),
        );
        let row = Row::new(("content-review-row", at), spoken);
        let words = words.max_w(crate::gui::theme::READER_MEASURE);
        Some(row.child(words).children(open))
    };
    let name = "Changes that are not available";
    keys.list("content-held-changes", name, root, height, draw, cx)
}

fn open_change(root: &mut SplatRoot, file: Option<(Uuid, String)>, cx: &mut Context<SplatRoot>) {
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
    let campaign = app.campaigns.active_id()?;
    let chosen = root.pages.campaigns.issues_open;
    let chosen = chosen.filter(|(of, _)| *of == campaign);
    let open = chosen.map_or(issues.open, |(_, open)| open);
    let mut section = Section::new("content-issues", issues.heading.clone(), open)
        .warning()
        .on_toggle(kit::on_edit(cx, move |root, open: &bool| {
            root.pages.campaigns.issues_open = Some((campaign, *open));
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
const NEEDED: &str = "Included automatically";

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
    let needed = root.app.campaign_content.needed_count();
    let last = (needed > 0).then(|| NEEDED_ROW.into());
    let index = Rc::new(kit::RowIndex::new(ids.chain(last).map(Some)));
    let count = rows.len() + usize::from(needed > 0);
    let shown = Rc::clone(&rows);
    let keys = kit::Keys::new(
        count,
        count,
        |root: &mut SplatRoot| &mut root.pages.campaigns.packages,
        move |_| Rc::clone(&index),
        move |root: &mut SplatRoot, at, _, cx| {
            let packages = content(root);
            packages.module = shown.get(at).map(|row| row.id);
            packages.kind = Kind::All;
            root.pages.campaigns.entries.reset();
            cx.notify();
            true
        },
    )
    .open_words("Show the entries in this package")
    .start_at(Some(
        open.map_or_else(|| NEEDED_ROW.into(), |id| id.to_string()),
    ))
    .commands(|root, id| {
        let Ok(id) = id.parse::<Uuid>() else {
            return Vec::new();
        };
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
    })
    .menus_on(|id| id != NEEDED_ROW);
    let height = Density::Glance.row() + XS;
    let mut items = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let (package, checked, selected) = (row.id, row.checked, open == Some(row.id));
        let detail = row.detail();
        let what = match checked {
            true => format!("Stop using {}.", row.name),
            false => "Choose the whole package, also the entries that you add later.".to_owned(),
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
            kit::secondary_text(detail.clone()),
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
                .grows()
                .selected(selected)
                .child(line)
                .into(),
        );
    }
    if needed > 0 {
        let entries = crate::design::count(needed, "entry", "entries");
        let row = kit::two_line_row("content-needed", NEEDED, entries, open.is_none())
            .bind(&keys, rows.len(), cx.weak_entity())
            .height(height);
        items.push(row.wrap(|row| kit::v_flex().child(kit::rule()).child(row)));
    }
    let packages = keys.column("content-packages", "Packages", root, items, window, cx);
    let left = kit::v_flex()
        .gap(XS)
        .child(list_head("Packages".into(), 0))
        .child(packages);
    let column = kit::EdgeColumn::new(
        kit::edge::PACKAGES,
        kit::edge::Side::Left,
        px(236.0),
        px(180.0)..=px(420.0),
    );
    let left_width = column.width(room, cx);
    // Keep a short file repair result in the package column. Longer results about
    // the entries and their dependencies still have the width of the page.
    let campaigns = &root.app.campaigns;
    let latest = campaigns.packages.newest_first().next();
    if let Some(repair) = latest
        && campaigns
            .active_id()
            .is_some_and(|id| repair.object == id.to_string())
        && root
            .app
            .campaign_content
            .acts
            .newest_first()
            .next()
            .is_none_or(|act| act.id < repair.id)
    {
        kit::results::beside_editor(left_width, window, cx);
    }
    let width = room - left_width - M;
    let selected = rows.iter().find(|row| open == Some(row.id));
    let shown_entries = entries(root, selected, width, window, cx);
    let left = div()
        .size_full()
        .pr(SPLITTER_WIDTH / 2.0)
        .child(kit::scroll_column("package-list-scroll", left));
    let right = div().flex_1().min_w_0().h_full();
    let right = right.child(kit::KeyList::menu_room(shown_entries));
    kit::flex_row()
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
fn package_head(row: &PackageRow, found: Option<&Found>, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let package = row.id;
    // `All kinds` gives the count.
    let head = list_head(row.name.clone(), 0);
    let (choose, clear) = ("content-choose-all", "content-choose-none");
    // With a search or a kind, the buttons act on what the list shows.
    let Some(found) = found else {
        let choose = Button::secondary(choose, "Choose whole package")
            .density(Density::Read)
            .hint("Every entry, also the ones that you add later")
            .on_click(kit::clicked(cx, move |root| {
                content(root).toggle_package(package, true)
            }));
        let clear = Button::quiet(clear, "Clear whole package")
            .density(Density::Read)
            .blocked((!row.chosen).then_some("Nothing here is chosen."))
            .on_click(kit::clicked(cx, move |root| {
                content(root).toggle_package(package, false)
            }));
        return head
            .child(kit::secondary_text(row.uses()))
            .children((!row.checked).then_some(choose))
            .child(clear);
    };
    let (total, chosen) = (found.ids.len(), found.chosen);
    let act = |on: bool| {
        kit::clicked(cx, move |root: &mut SplatRoot| {
            content(root).choose_found(package, on)
        })
    };
    let choose = Button::secondary(choose, format!("Choose {}", grouped_number(total - chosen)))
        .density(Density::Read)
        .hint("The entries on this list that are not chosen")
        .on_click(act(true));
    let clear = Button::quiet(clear, format!("Clear {}", grouped_number(chosen)))
        .density(Density::Read)
        .hint("The chosen entries on this list")
        .on_click(act(false));
    head.child(kit::secondary_text(format!(
        "{} of {} match",
        grouped_number(total),
        grouped_number(row.total)
    )))
    .children((chosen < total).then_some(choose))
    .children((chosen > 0).then_some(clear))
}

/// The kinds of the entries that match the search, as in the Library.
fn kinds(
    found: &Found,
    kind: Kind,
    width: Pixels,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    if found.kinds.len() < 2 && kind == Kind::All {
        return None;
    }
    let all = found.kinds.iter().map(|(_, count)| count).sum();
    let all = [(Kind::All, all)].into_iter();
    let kinds: Vec<_> = all.chain(found.kinds.iter().copied()).collect();
    let at = kinds.iter().position(|(other, _)| *other == kind);
    let options = kinds.iter().map(|(kind, count)| {
        let count = crate::design::count(*count, "", "");
        let label = kind.label();
        (label, format!("{label} {}", count.trim()))
    });
    let tabs = kit::Segmented::keyed("content-kinds", options, at.unwrap_or(0))
        .small()
        .on_select(kit::on_edit(cx, move |root: &mut SplatRoot, at: &usize| {
            content(root).kind = kinds[*at].0;
            root.pages.campaigns.entries.reset();
        }));
    let (tabs, _) = tabs.fit(width, window);
    Some(kit::tabs::scope(div().flex().child(tabs), "content-kinds").into_any_element())
}

fn list_head(name: String, total: usize) -> gpui::Div {
    kit::wrapping_row()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::text::group_label(name, total))
}

impl kit::RowIds<SplatRoot> for EntryIds {
    fn id(&self, row: usize) -> Option<SharedString> {
        kit::key_list::visit(1);
        Some(self.get(row)?.to_string().into())
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        kit::key_list::visit(1);
        self.position(&id.parse().ok()?)
    }
}

fn entries(
    root: &mut SplatRoot,
    selected: Option<&PackageRow>,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let found = root.app.campaign_content.found();
    let (ids, kind) = (Rc::new(found.ids.clone()), root.app.campaign_content.kind);
    let search = root.app.campaign_content.search.clone();
    let package = selected.map(|row| row.id);
    let stacked = width < crate::gui::theme::READER_MEASURE;
    let height = match package {
        Some(_) if !stacked => Density::Scan.row(),
        _ => Density::Glance.row() + XS,
    };
    let (head, total, find, list_name, empty) = match selected {
        Some(row) => (
            {
                let filtered = !search.is_empty() || kind != Kind::All;
                package_head(row, filtered.then_some(&*found), cx)
            },
            row.total,
            "Find an entry in this package",
            "Entries in this package",
            "No entries yet.",
        ),
        None => {
            let needed = root.app.campaign_content.needed_count();
            (
                list_head(NEEDED.into(), needed),
                needed,
                "Find a needed entry",
                "Needed entries",
                "No other entries are needed.",
            )
        }
    };
    let index = ids.clone();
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
        move |_| index.clone(),
        move |root: &mut SplatRoot, at, window, cx| {
            let entry = acted.get(at);
            if let Some(&entry) = entry {
                open(entry)(root, window, cx);
            }
            entry.is_some()
        },
    )
    .open_words("Open this entry in Lookup");
    if let Some(package) = package {
        keys = keys.toggle_on_space(
            "Tick or untick an unlocked entry and save it now",
            move |root, at, _, cx| {
                let packages = content(root);
                if let Some(&id) = toggled.get(at)
                    && let Some(entry) = packages.entry_row(id)
                {
                    packages.toggle_entry(package, id, !entry.checked);
                    cx.notify();
                }
            },
        );
    }
    let keys = keys.commands(move |root, entry| {
        let Ok(entry) = entry.parse() else {
            return Vec::new();
        };
        if package.is_some() {
            let beside = kit::RowAction::Beside;
            return vec![kit::RowCommand::keyed(
                beside,
                "Open in Lookup",
                open(entry),
            )];
        }
        let users = root.app.campaign_content.needed_users(entry).into_iter();
        let users = users.map(|(id, name)| kit::RowCommand::menu(format!("Open {name}"), open(id)));
        users.collect()
    });
    let owner = package
        .or(root.app.campaigns.active_id())
        .unwrap_or_default();
    let field = id("entry_search", owner);
    let clear = ElementId::NamedChild(std::sync::Arc::new(field.clone()), "clear".into());
    let typed = |root: &mut SplatRoot, words: &str| {
        content(root).search = words.to_owned();
        root.pages.campaigns.entries.reset();
    };
    let none = (total > 0).then(|| kit::NoMatches::new(field.clone(), "entries", &search));
    let field = TextField::search_for(field, search, find, "Find entries…", cx, typed)
        .clearable(clear, "Clear package search");
    let column = kit::v_flex()
        .gap(XS)
        .size_full()
        .min_h_0()
        .child(head)
        .child(keys.field(field, cx))
        .children(package.and_then(|_| kinds(&found, kind, width, window, cx)));
    if ids.is_empty() {
        let empty = none.is_none().then(|| kit::help(empty.to_owned()));
        return column.children(empty).children(none).into_any_element();
    }
    let row_keys = keys.clone();
    let show_source = width >= crate::gui::theme::LIST_MEASURE;
    let width = width.min(crate::gui::theme::READER_MEASURE * 2.0);
    let draw = move |root: &mut SplatRoot, at: usize, _: &mut Window, cx: &mut Context<_>| {
        let entry = ids[at];
        let row = root.app.campaign_content.entry_row(entry)?;
        let subject = row.subject();
        let required = row.needed.is_some();
        let (needed, names) = row.needed.unzip();
        let detail =
            crate::design::joined([row.subtitle.as_str(), needed.as_deref().unwrap_or_default()]);
        let active = row_keys.active(root) == Some(at);
        let Some(package) = package else {
            let needed = id("content-needed-row", entry);
            return Some(
                kit::two_line_row(needed, subject, detail, active)
                    .bind(&row_keys, at, cx.weak_entity())
                    .height(height),
            );
        };
        let click = row_keys.clone();
        let press = cx.listener(move |root, _, window, cx| {
            cx.stop_propagation();
            click.track_active(root, at);
            content(root).toggle_entry(package, entry, !row.checked);
            root.pages.campaigns.entries.focus(window, cx);
            cx.notify();
        });
        let check = id("content-entry", entry);
        // The campaign uses it for another entry, so it has no box.
        let check = match &names {
            Some(names) => Button::quiet(check, "")
                .icon(crate::gui::icons::READ_ONLY)
                .name(format!("{subject} stays"))
                .hint(names.clone())
                .compact()
                .on_click(press)
                .into_any_element(),
            None => Checkbox::new(check, "", row.checked)
                .name(format!("Use {subject}"))
                .on_click(press)
                .into_any_element(),
        };
        let c = colors();
        let name = || kit::text::one_line(Type::Body, c.text, row.name.clone());
        let source = |which| kit::text::path_line(Type::Small, c.muted, which);
        let words = |line| kit::text::one_line(Type::Small, c.muted, line);
        let (title, subtitle) = match (row.distinction, needed) {
            // Put the source beside the name and keep the reason below it.
            (Some(_), Some(reason)) if stacked => (
                kit::text::path_line(Type::Body, c.text, subject.clone()),
                words(reason),
            ),
            (Some(which), _) if stacked => (name(), source(which)),
            (Some(_), _) => (name(), source(detail.clone())),
            (None, _) => (name(), words(detail.clone())),
        };
        let title = title.min_w_0().when(required && !stacked, |title| {
            let share = if show_source { 0.4 } else { 0.6 };
            title.flex_shrink_0().max_w(relative(share))
        });
        let subtitle = subtitle.min_w_0();
        // The file is a fact of the entry, for the hint and the open entry.
        let hint = [row.name.clone(), names.unwrap_or(detail), row.path].join("\n");
        let words = if stacked {
            kit::list::two_lines(title, subtitle)
        } else {
            kit::h_flex()
                .gap(S)
                .flex_1()
                .min_w_0()
                .child(title)
                .child(subtitle)
        };
        let words = words
            .max_w(width)
            .id(id("content-entry-words", entry))
            .with_tooltip(hint);
        Some(
            Row::new(id("content-entry-name", entry), subject)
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
