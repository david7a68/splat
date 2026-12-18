//! Campaign → Packages: the
//! save row of the package choices, the issues, then the package list beside the chosen
//! package's entries (or `Included automatically`), and the page's footer.
use crate::campaign_content::view::{APPLY_HINT, Ready, RepairRow, Review, SaveBar};
use crate::gui::kit::{
    self, Button, Checkbox, Message, Pane, Row, Section, TextField, Tone, WithTooltip as _,
};
use crate::gui::theme::{Density, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::*, px,
};

fn id(prefix: &str, uuid: uuid::Uuid) -> ElementId {
    ElementId::Name(SharedString::from(format!("{prefix}-{uuid}")))
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::title::Reload>) {
    let c = colors();
    let ready = {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        let ready = app
            .campaign_content
            .prepare(ctx, &app.campaigns, app.recovery.drafts_mut());
        if std::mem::take(&mut app.campaign_content.open_run_settings) {
            app.set_campaign_tab(crate::CampaignTab::RunSettings);
        }
        ready
    };
    let active = match ready {
        Ready::NoCampaign => {
            return (
                kit::body_text("Select a campaign first.").into_any_element(),
                None,
            );
        }
        Ready::PreviousUnsaved => {
            let body = kit::v_flex()
                .gap(XS)
                .child(kit::heading(kit::Heading::Section("Unsaved package selections or repairs"), true))
                .child(kit::body_text("The previous campaign still has pending changes. Select it again to save them, or discard and switch.",
                ))
                .child(
                    Button::destructive("content-discard-switch", "Discard and switch campaign")
                        .on_click(kit::clicked(cx, |root| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content
                                .discard_and_switch(ctx, &app.campaigns);
                        })),
                )
                .into_any_element();
            return (body, None);
        }
        Ready::Page(active) => active,
    };
    let lines = root
        .app
        .campaign_content
        .footer_lines(&root.app.campaigns, &active);
    let footer_active = active.clone();
    let scope = kit::UndoScope::new("campaign-content");
    let footer = kit::messages::lines(
        "campaign-content-footer",
        &scope,
        lines,
        kit::messages::handler(cx, move |root, press, _, cx| {
            let crate::gui::SplatRoot { app, ctx, .. } = root;
            app.campaign_content
                .footer_press(ctx, &mut app.campaigns, &footer_active, press);
            cx.notify();
        }),
    );
    // Give the entries their own list measure. The save and repair rows share their edge.
    let room = kit::FormLayout::new(root.page_width(window, cx)).room();
    let mut column = kit::v_flex().w(room);
    let (bar, rows, target) = saves(root);
    let mut pane = Pane::form("campaign-content", &scope).fixed();
    if let Some(bar) = &bar {
        pane = pane.header(save_bar(bar, target == Some(SaveTarget::Selections), cx));
    }
    let missing_folder = matches!(active.path.try_exists(), Ok(false));
    if root.app.campaign_content.errors_are_content() {
        let (error, reconcile) =
            root.app
                .campaign_content
                .content_errors(&root.app.campaigns, &active, missing_folder);
        if let Some((words, action)) = error {
            let mut message = Message::new(Tone::Error, words);
            if let Some(action) = action {
                let write = active.clone();
                message = message.action(
                    Button::secondary("content-write-campaign", action).on_click(kit::clicked(
                        cx,
                        move |root| {
                            let app = &mut root.app;
                            app.campaign_content
                                .write_campaign_now(&mut app.campaigns, &write);
                        },
                    )),
                );
            }
            if action.is_none() && bar.is_none() && !root.app.campaign_content.loading() {
                let retry = active.clone();
                message = message.action(
                    Button::secondary("content-retry", "Try again")
                        .blocked(
                            root.app
                                .campaign_content
                                .dirty()
                                .then_some("Save or discard the open repairs first."),
                        )
                        .on_click(kit::clicked(cx, move |root| {
                            let SplatRoot { app, ctx, .. } = root;
                            if !app.campaign_content.dirty() {
                                app.campaign_content.reload_now(ctx, &app.campaigns, &retry);
                            }
                        })),
                );
            }
            column = column.child(message);
        }
        if let Some(words) = reconcile {
            column = column.child(Message::new(Tone::Error, words));
        }
    }
    let editing = rows.iter().any(|row| row.state.is_some());
    column = column.children(repairs(root, rows, target, &active, window, cx));
    if missing_folder {
        // A moved folder is the usual cause: choosing where it is now comes first. The choice
        // opens the details form on Link and folder with that folder, for Save details.
        let (moved, folder) = (active.clone(), active.clone());
        column = column.child(
            Message::new(Tone::Warning, "The campaign folder is missing.")
                .detail(kit::secondary_text(active.path.display().to_string()))
                .action(
                    Button::secondary("content-choose-folder", "Choose the new folder…").on_click(
                        kit::clicked(cx, move |root| {
                            let campaigns = &mut root.app.campaigns;
                            campaigns.start_edit(&moved, true);
                            campaigns.browse_folder();
                            root.app.set_campaign_tab(crate::CampaignTab::Link);
                        }),
                    ),
                )
                .action(
                    Button::quiet("content-create-folder", "Create campaign folder").on_click(
                        kit::clicked(cx, move |root| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content
                                .create_folder(ctx, &app.campaigns, &folder);
                        }),
                    ),
                ),
        );
    }
    if root.app.campaign_content.loading() {
        column = column.child(
            kit::flex_row()
                .gap(S)
                .child(kit::icon(icons::BUSY, Type::Body, c.connection.busy))
                .child(kit::body_text("Loading…")),
        );
    } else {
        column = column.children(review(root, window, cx));
        column = column.children(issues(root, &active, cx));
    }
    // Only the diagnostics scroll above the two lists. Save stays in the pane header.
    // At rest an empty diagnostics column takes no height.
    let show_lists = bar.is_some() && !root.app.campaign_content.loading();
    let limit = if !show_lists {
        1.0
    } else if editing {
        0.84
    } else {
        0.72
    };
    pane = pane.child(
        kit::v_flex()
            .max_h(gpui::relative(limit))
            .flex_none()
            .child(kit::scroll::scroll_column("content-checks", column).fit()),
    );
    if show_lists {
        pane = pane
            .child(kit::rule())
            .child(lists(root, &active, room, window, cx));
    }
    let body = gpui::div()
        .id("campaign-content-keys")
        .key_context("CampaignPackages")
        .size_full()
        .child(pane.messages(footer))
        .into_any_element();
    let reload = bar
        .filter(|bar| bar.state().word() == crate::design::save_row::SaveWord::NoChanges)
        .map(|bar| {
            kit::title::Reload::new(
                "content-reload",
                "Read this campaign’s package choices and entries from disk again",
                bar.reload_blocked
                    .then_some("Save or discard your changes first."),
                kit::clicked(cx, move |root| {
                    let SplatRoot { app, ctx, .. } = root;
                    if app.campaigns.active_campaign().as_ref() != Some(&active)
                        || app.campaign_content.dirty()
                    {
                        return;
                    }
                    app.campaign_content
                        .reload_now(ctx, &app.campaigns, &active);
                    // Library counts links from the same files with Lookup’s index.
                    app.lookup.check_files();
                }),
            )
        });
    (body, reload)
}

/// Add package opens Manage packages in the Library, which explains what a package is.
fn sources(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let mut row = kit::wrapping_row()
        .justify_between()
        .child(kit::text::group_label("Packages", 0))
        .child(
            Button::quiet("content-add-package", "Add package…")
                .blocked(root.app.library.page_locked())
                .density(Density::Read)
                .hint("Opens Manage packages in the Library")
                .on_click(cx.listener(|root, _, _, cx| {
                    if root.app.library.page_locked().is_some() {
                        return;
                    }
                    root.app
                        .library
                        .open_package_form(crate::library::model::PackageFocus::Folder);
                    root.show_page(crate::Page::Library, cx);
                })),
        );
    if root.app.library.dirty() {
        row = row.child(kit::button::line([Button::quiet(
            "content-return-entry",
            "Return to Library draft",
        )
        .density(Density::Read)
        .on_click(
            cx.listener(|root, _, _, cx| root.show_page(crate::Page::Library, cx)),
        )]));
    }
    row
}

#[derive(PartialEq, Eq)]
enum SaveTarget {
    Repair(crate::design::text_draft::DraftId),
    Selections,
}

impl super::super::save::Form for SaveTarget {
    fn key(&self) -> SharedString {
        match self {
            Self::Selections => crate::SettingsForm::Packages.key(),
            Self::Repair(id) => format!("repair:{id:?}").into(),
        }
    }
}

/// Resolve the key by the visible form's identity before checking its validity.
/// A closed repair is never a candidate. Two pending forms need focus.
fn saves(root: &mut SplatRoot) -> (Option<SaveBar>, Vec<RepairRow>, Option<SaveTarget>) {
    let open = &root.pages.campaigns.repairs_open;
    let content = &mut root.app.campaign_content;
    let bar = content.save_bar();
    let rows = content.repair_rows(&|path| open.contains(path));
    let selections = bar.iter().map(|bar| {
        let state = bar.state();
        (
            SaveTarget::Selections,
            state.discard_shown() || state.can_save(),
        )
    });
    let repairs = rows.iter().filter_map(|row| {
        let state = row.state.as_ref()?;
        Some((SaveTarget::Repair(row.key.draft()), state.discard_shown()))
    });
    let target = root.pages.save.owner(selections.chain(repairs));
    (bar, rows, target)
}

pub(super) fn save_key(root: &mut SplatRoot) {
    let (_, rows, target) = saves(root);
    let crate::gui::SplatRoot { app, ctx, .. } = root;
    match target {
        Some(SaveTarget::Repair(id)) => {
            if let Some(row) = rows.iter().find(|row| row.key.draft() == id)
                && row.state.as_ref().is_some_and(|state| state.can_save())
            {
                app.campaign_content
                    .save_repair(ctx, &app.campaigns, row.key);
            }
        }
        Some(SaveTarget::Selections) => app.campaign_content.save_now(),
        None => {}
    }
}

/// The invalid notes in repair (`repair_section`): each one's message with `Repair` (or
/// `Close repair`), and under an open one its editor and save row.
fn repairs(
    root: &mut SplatRoot,
    rows: Vec<RepairRow>,
    target: Option<SaveTarget>,
    active: &crate::persistence::Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if rows.is_empty() {
        return None;
    }
    let mut any_open = false;
    // In short windows keep the repair actions and the first entries in view together.
    let editors = rows.iter().filter(|row| row.state.is_some()).count().max(1);
    let height = (window.viewport_size().height / 3.0 / editors as f32)
        .min(px(320.0))
        .max(Density::Read.row() * 2.0);
    let mut column = kit::v_flex().w_full();
    for (at, row) in rows.into_iter().enumerate() {
        let toggle_path = row.path.clone();
        column = column.child(
            div().pb(S).child(
                Message::new(row.tone, row.words).actions_under().action(
                    Button::secondary(
                        ("content-repair-toggle", at),
                        if row.state.is_some() {
                            "Close repair"
                        } else {
                            "Repair"
                        },
                    )
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, move |root| {
                        let open = &mut root.pages.campaigns.repairs_open;
                        if !open.remove(&toggle_path) {
                            open.insert(toggle_path.clone());
                            root.pages.campaigns.focus_repair = Some(toggle_path.clone());
                        }
                    })),
                ),
            ),
        );
        let Some(state) = row.state else {
            continue;
        };
        any_open = true;
        let word = crate::gui::kit::Status::of(&state.status());
        let discard = state.discard_shown();
        let editors = &mut root.pages.campaigns;
        let handle = editors
            .repair_editors
            .entry((active.id, row.path.clone()))
            .or_insert_with(|| kit::EditorHandle::new("", window, cx));
        if editors.focus_repair.as_ref() == Some(&row.path) {
            editors.focus_repair = None;
            let at = row
                .draft
                .lines()
                .take(row.error_line.unwrap_or(1).saturating_sub(1))
                .map(|line| line.len() + 1)
                .sum::<usize>()
                .min(row.draft.len());
            handle.show_words(row.draft.clone(), window, cx);
            handle.focus(window, cx);
            handle.set_caret(at, cx);
        }
        let blocked = state.save_blocked().map(str::to_owned);
        let form = SaveTarget::Repair(row.key.draft());
        let owns_save = target.as_ref() == Some(&form);
        let primary =
            owns_save && state.save_weight() == crate::design::save_row::SaveWeight::Primary;
        let save = Button::primary_when(primary, ("content-repair-save", at), "Save repaired note")
            .density(Density::Read)
            .key_when("Ctrl+S", owns_save && state.can_save())
            .blocked(blocked);
        let key = row.key;
        let form =
            kit::v_flex()
                .key_context(super::super::save::scope(form))
                .child(kit::group_heading("Repair", 0, true))
                .child(
                    div().h(height).child(
                        kit::TextEditor::new(
                            ElementId::Name(SharedString::from(format!(
                                "content-repair-editor-{}",
                                row.path
                            ))),
                            row.draft,
                        )
                        .handle(handle)
                        .name(crate::world::repair::editor_name(&row.path))
                        .mono()
                        .fill()
                        .on_change(crate::gui::kit::on_edit(cx, move |root, words: &str| {
                            root.app.campaign_content.edit_repair(key.draft(), words);
                        })),
                    ),
                )
                .child(
                    kit::wrapping_row()
                        .gap(S)
                        .py(XS)
                        .child(kit::status(&word))
                        .when(discard, |line| {
                            line.child(
                                Button::quiet(("content-repair-discard", at), "Discard")
                                    .density(Density::Read)
                                    .on_click(kit::clicked(cx, move |root| {
                                        root.app.campaign_content.discard_repair(key);
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .child(save.on_click(kit::clicked(cx, move |root| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content.save_repair(ctx, &app.campaigns, key);
                        }))),
                );
        column = column.child(form);
    }
    if any_open {
        column = column.child(kit::gap(S));
    }
    Some(column.into_any_element())
}

/// The save row: the choices' state and Discard, why Save waits, and
/// `Save selections`.
fn save_bar(bar: &SaveBar, owns_key: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let state = bar.state();
    let row = kit::SaveRow::new(crate::SettingsForm::Packages, "Save selections", &state)
        .shared_key(owns_key)
        .on_save(kit::clicked(cx, |root| {
            root.app.campaign_content.save_now();
        }))
        .on_discard(kit::clicked(cx, |root| {
            root.app.campaign_content.discard_choices();
        }));
    div()
        .key_context(super::super::save::scope(SaveTarget::Selections))
        .child(row)
        .into_any_element()
}

#[cfg(test)]
thread_local! {
    /// How many review rows were built (tests).
    pub(super) static REVIEW_ROWS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One row of the review: a box for a change that can apply, or its words and why it cannot.
fn review_row(
    rows: &std::sync::Arc<crate::campaign_content::view::ReviewRows>,
    at: usize,
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    #[cfg(test)]
    REVIEW_ROWS_BUILT.with(|built| built.set(built.get() + 1));
    let row = &rows.rows[at];
    let element = match &row.blocked {
        Some(reason) => {
            let label = format!("{} · On hold · {reason}", row.name);
            let mut line = kit::wrapping_row()
                .gap(S)
                .child(kit::target(kit::body_text(label.clone()), label));
            if let Some((id, path)) = row.review_file.clone() {
                let campaign = root.app.campaigns.active_id();
                line = line.child(
                    Button::quiet(("content-review-open", at), "Open in Library")
                        .density(Density::Read)
                        .name(format!("Open {path} in Library"))
                        .blocked(root.app.library.page_locked())
                        .on_click(cx.listener(move |root, _, _, cx| {
                            let app = &mut root.app;
                            if app.library.page_locked().is_some()
                                || app.campaigns.active_id() != campaign
                            {
                                return;
                            }
                            app.library.show_campaign_entries();
                            app.library.read_file(
                                crate::lookup::EntryFile {
                                    folder: crate::lookup::Folder::Campaign,
                                    id,
                                    path: path.clone(),
                                    heading: None,
                                },
                                campaign,
                            );
                            root.show_page(crate::Page::Library, cx);
                        })),
                );
            }
            line.into_any_element()
        }
        None => {
            let shown = rows.clone();
            Checkbox::new(("content-review", at), row.words.clone(), row.chosen)
                .on_click(kit::clicked(cx, move |root| {
                    root.app.campaign_content.toggle_change(&shown, at);
                }))
                .into_any_element()
        }
    };
    div().pb(XS).child(element).into_any_element()
}

/// `Campaign package: changes to review` (`reconcile_section`): each change the check found, a box
/// to tick it (or why it is not available), and `Apply N changes`. Nothing moves until the DM
/// applies; while the Apply runs, its progress stands in their place.
fn review(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let (rows, apply, refusal) = match root.app.campaign_content.review()? {
        Review::Applying => {
            return Some(
                kit::flex_row()
                    .gap(S)
                    .py(XS)
                    .child(kit::icon(icons::BUSY, Type::Body, c.connection.busy))
                    .child(kit::body_text("Applying changes to the campaign package…"))
                    .into_any_element(),
            );
        }
        Review::List {
            rows,
            apply,
            refusal,
        } => (rows, apply, refusal),
    };
    // Whole rows share the page's scroll. A long review builds only one group at a
    // time, and a taller window shows more rows before Next.
    let page = ((window.viewport_size().height / (Density::Read.row() + XS)) / 3.0)
        .floor()
        .max(1.0) as usize;
    let total = rows.rows.len();
    let start = root
        .pages
        .campaigns
        .review_start
        .min(total.saturating_sub(1))
        / page
        * page;
    let end = (start + page).min(total);
    let mut list = kit::v_flex();
    if total > page {
        list = list.child(
            kit::Pager::new(
                "review",
                start.checked_sub(page),
                (end < total).then_some(end),
            )
            .count(format!("{}–{end} of {total}", start + 1))
            .on_turn(kit::on_edit(cx, |root, &at| {
                root.pages.campaigns.review_start = at
            })),
        );
    }
    if rows.available > 1 {
        let other = rows.chosen_rows
            - rows.rows[start..end]
                .iter()
                .filter(|row| row.chosen)
                .count();
        let actions = [(true, "Select all"), (false, "Clear all")].map(|(selected, label)| {
            let shown = rows.clone();
            Button::quiet(("content-review-all", usize::from(selected)), label)
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    root.app.campaign_content.select_changes(&shown, selected);
                }))
        });
        list = list.child(kit::button::flush_line(actions).when(total > page, |line| {
            line.child(kit::secondary_text(format!(
                "{other} selected on other pages"
            )))
        }));
    }
    for at in start..end {
        if at == rows.available.max(start) {
            list = list.child(kit::text::group_label(
                format!("Not available ({})", total - rows.available),
                0,
            ));
        }
        list = list.child(review_row(&rows, at, root, cx));
    }

    Some(
        kit::v_flex()
            .gap(XS)
            .pb(S)
            .child(kit::heading(
                kit::Heading::Section("Campaign package: changes to review"),
                true,
            ))
            .children((rows.available > 0).then(|| kit::help(APPLY_HINT)))
            .child(list)
            .when(rows.available == 0, |column| {
                column.children(refusal.map(kit::help))
            })
            .when(rows.available > 0, |column| {
                column.child(
                    kit::button::toolbar(
                        Button::secondary("content-review-apply", apply)
                            .density(Density::Read)
                            .hint(APPLY_HINT)
                            .blocked(refusal)
                            .on_click(kit::clicked(cx, move |root| {
                                let crate::gui::SplatRoot { app, ctx, .. } = root;
                                app.campaign_content
                                    .apply_changes(ctx, &app.campaigns, &rows);
                            })),
                    )
                    .flex_wrap()
                    .child(kit::help(
                        refusal.unwrap_or("Saving selections leaves these changes for review."),
                    )),
                )
            })
            .into_any_element(),
    )
}

/// The Campaign.md flags, the errors and missing dependencies, under one caret heading.
fn issues(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let issues = root.app.campaign_content.issues(active)?;
    let flag = |(words, choose): (String, bool), at: usize, cx: &mut Context<SplatRoot>| {
        let mut message = Message::new(Tone::Warning, words);
        if choose {
            message = message.action(
                Button::secondary(("content-choose-rules", at), "Choose in Rules and runs")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.set_campaign_tab(crate::CampaignTab::RunSettings);
                    })),
            );
        }
        message.into_any_element()
    };
    let flagged = !issues.flags.is_empty();
    let open = root.pages.campaigns.issues_open[usize::from(flagged)].unwrap_or(flagged);
    let missing = !issues.missing.is_empty() && !open && root.app.campaign_content.needed_shown();
    let mut section = Section::new("content-issues", issues.heading, open)
        .warning()
        .on_toggle(kit::on_edit(cx, move |root, open: &bool| {
            root.pages.campaigns.issues_open[usize::from(flagged)] = Some(*open);
        }));
    if open {
        for (at, f) in issues.flags.into_iter().enumerate() {
            section = section.child(flag(f, at, cx));
        }
        for error in issues.errors {
            section = section.child(kit::secondary_text(error));
        }
        for (at, (words, repairs)) in issues.missing.into_iter().enumerate() {
            let mut message = Message::new(Tone::Warning, words);
            for (index, (label, repair)) in repairs.into_iter().enumerate() {
                message = message.action(
                    Button::secondary(
                        ElementId::Name(SharedString::from(format!("content-repair-{at}-{index}"))),
                        label,
                    )
                    .on_click(kit::clicked(cx, move |root| {
                        root.ctx
                            .set(crate::requests::OPEN_LIBRARY_REPAIR, repair.clone());
                    })),
                );
            }
            section = section.child(message);
        }
        if !issues.affected.is_empty() {
            let mut affected =
                kit::wrapping_row()
                    .gap(S)
                    .child(kit::secondary_text(crate::design::count(
                        issues.affected.len(),
                        "affected encounter",
                        "affected encounters",
                    )));
            for (entry, name) in issues.affected {
                affected = affected.child(
                    kit::Link::new(id("content-open-affected", entry), format!("Open {name}"))
                        .on_click(kit::clicked(cx, move |root| {
                            root.app.campaign_content.open_in_lookup(entry);
                        })),
                );
            }
            section = section.child(affected);
        }
    }
    if missing {
        return Some(
            kit::wrapping_row()
                .gap(S)
                .child(section)
                .child(
                    Button::quiet("content-show-missing", "Show missing entries")
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, move |root| {
                            root.pages.campaigns.issues_open[usize::from(flagged)] = Some(true);
                        })),
                )
                .into_any_element(),
        );
    }
    Some(section.into_any_element())
}

/// The package list, left; the chosen package's entries or `Included automatically`, right.
/// The package list's column (236 px at first, 180 to 420 px): the DM drags its edge, and the width
/// is kept with the other columns' (`kit::edge`), here and after a restart; Home on its splitter
/// gives the natural width back.
fn modules_column() -> kit::EdgeColumn {
    kit::EdgeColumn::new(
        kit::edge::PACKAGES,
        kit::edge::Side::Left,
        px(236.0),
        px(180.0)..=px(420.0),
    )
}

fn lists(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    room: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let campaign = active.id;
    let rows = std::rc::Rc::new(root.app.campaign_content.package_rows(&root.app.campaigns));
    let needed = root.app.campaign_content.needed_count();
    let needed_shown = root.app.campaign_content.needed_shown();
    // The packages and `Included automatically` as one key list (`kit::Keys`): Up and Down
    // move, Enter shows the row's pane, and a package's menu uses it or stops. A few packages
    // (exempt from the scale rules): the index is built with the rows.
    let index = std::rc::Rc::new(kit::RowIndex::new(
        rows.iter()
            .map(|row| Some(SharedString::from(row.id.to_string())))
            .chain([Some(SharedString::from(NEEDED_ROW))]),
    ));
    let open = if needed_shown {
        Some(NEEDED_ROW.to_owned())
    } else {
        rows.iter()
            .find(|row| row.selected)
            .map(|row| row.id.to_string())
    };
    let acted = std::rc::Rc::clone(&rows);
    let keys = kit::Keys::new(
        rows.len() + 1,
        rows.len() + 1,
        |root: &mut SplatRoot| &mut root.pages.campaigns.packages,
        move |root: &mut SplatRoot, row, _, cx| {
            match acted.get(row) {
                Some(package) => root.app.campaign_content.select_package(package.id),
                None => root.app.campaign_content.select_needed(),
            }
            cx.notify();
        },
    )
    .start_at(open)
    .row_menus(
        move |_| std::rc::Rc::clone(&index),
        |id| id.parse().ok(),
        move |root, id| package_commands(root, campaign, id),
    );
    let mut items = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let module = row.id;
        let checked = row.checked;
        let detail = match row.mark {
            Some((tone, _)) => {
                let (icon, color) = tone.parts_in(c.result);
                kit::flex_row()
                    .gap(XS)
                    .child(kit::icon(icon, Type::Small, color))
                    .child(kit::text::one_line(
                        Type::Small,
                        c.muted,
                        row.detail.clone(),
                    ))
            }
            None => kit::text::one_line(Type::Small, c.muted, row.detail.clone()),
        };
        let spoken = match row.mark {
            Some((_, words)) => format!("{} · {words} · {}", row.name, row.detail),
            None => format!("{} · {}", row.name, row.detail),
        };
        let check = Checkbox::new(id("content-use", module), "", checked)
            .name(format!("Use {}", row.name))
            .mixed(row.indeterminate)
            .hint(if checked {
                format!("{}. Stop using {}.", row.detail, row.name)
            } else {
                format!(
                    "{}. Choose the whole package, including future additions.",
                    row.detail
                )
            })
            .on_click(cx.listener(move |root, _, _, cx| {
                cx.stop_propagation();
                root.app
                    .campaign_content
                    .toggle_package(campaign, module, !checked);
                cx.notify();
            }));
        let label = kit::list::two_lines(
            kit::list::title(row.name.clone(), row.selected, &[]),
            detail,
        )
        .flex_initial();
        let package = Row::new(id("content-package", module), spoken)
            .bind(&keys, at, cx.weak_entity())
            .height(Density::Glance.row() + XS)
            .selected(row.selected)
            .child(
                kit::h_flex()
                    .w_full()
                    .gap(XS)
                    .child(kit::row_control(div().flex_none().child(check)))
                    .child(label),
            );
        items.push(
            kit::v_flex()
                .child(package)
                .children(row.note.clone().map(|note| {
                    div()
                        .pl(px(48.0))
                        .id(id("content-users", module))
                        .child(kit::secondary_text(
                            row.note_short.clone().unwrap_or_else(|| note.clone()),
                        ))
                        .with_tooltip(note)
                }))
                .into_any_element(),
        );
    }
    let at = rows.len();
    items.push(
        kit::v_flex()
            .child(kit::rule())
            .child(
                kit::two_line_row(
                    "content-needed",
                    "Included automatically",
                    if needed == 0 {
                        String::new()
                    } else {
                        crate::design::count(needed, "entry", "entries")
                    },
                    needed_shown,
                )
                .bind(&keys, at, cx.weak_entity())
                .height(Density::Glance.row() + XS),
            )
            .into_any_element(),
    );
    let left = keys.column("content-packages", "Packages", root, items, window, cx);
    let left = kit::v_flex()
        .gap(XS)
        .child(sources(root, cx))
        .when(rows.is_empty(), |column| {
            column.child(kit::help(crate::library::presentation::PACKAGE_MEANS))
        })
        .child(left);
    let right = if root.app.campaign_content.needed_shown() {
        needed_column(root, active, cx)
    } else {
        package_column(
            root,
            active,
            room - modules_column().width(room, cx) - M,
            cx,
        )
    };
    // Keep both entry menus inside their column. Long paths can wrap above
    // the row over the diagnostics when there is little space below it.
    let right = kit::KeyList::menu_room(
        div()
            .relative()
            .size_full()
            .child(kit::layer::body_height_start(M))
            .child(right)
            .child(kit::layer::room_end()),
    );
    kit::flex_row()
        .key_context(super::super::save::scope(SaveTarget::Selections))
        .w_full()
        .flex_1()
        .min_h_0()
        .gap(M)
        .pt(XS)
        // The rows end clear of the splitter, which stands half over the column's edge.
        .child(
            modules_column().render(
                room,
                div()
                    .size_full()
                    .pr(crate::gui::theme::SPLITTER_WIDTH / 2.0)
                    .child(kit::scroll::scroll_column("package-list-scroll", left)),
                window,
                cx,
            ),
        )
        .child(div().flex_1().min_w_0().h_full().child(right))
        .into_any_element()
}

/// The id of `Included automatically` in the packages' key list.
const NEEDED_ROW: &str = "needed";

/// What a package's row does from its menu: use the package, or stop, as its box does.
/// `Included automatically` has no command.
fn package_commands(
    root: &mut SplatRoot,
    campaign: uuid::Uuid,
    module: uuid::Uuid,
) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some(row) = root
        .app
        .campaign_content
        .package_rows(&root.app.campaigns)
        .into_iter()
        .find(|row| row.id == module)
    else {
        return Vec::new();
    };
    let checked = row.checked;
    let words = if checked {
        format!("Stop using {}", row.name)
    } else {
        format!("Use {}", row.name)
    };
    vec![kit::RowCommand::menu(
        words,
        move |root: &mut SplatRoot, _, cx| {
            root.app
                .campaign_content
                .toggle_package(campaign, module, !checked);
            cx.notify();
        },
    )]
}

fn search(
    root: &SplatRoot,
    field: ElementId,
    name: &'static str,
    cx: &mut Context<SplatRoot>,
) -> TextField {
    let clear = ElementId::NamedChild(std::sync::Arc::new(field.clone()), "clear".into());
    TextField::search_for(
        field,
        root.app.campaign_content.search_words().to_owned(),
        name,
        "Find entries…",
        cx,
        |root, words| {
            root.app.campaign_content.set_search(words);
            root.pages.campaigns.needed.reset();
            root.pages.campaigns.entries.reset();
        },
    )
    .clearable(clear, "Clear package search")
}

fn needed_column(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut column =
        kit::v_flex()
            .gap(XS)
            .child(
                kit::h_flex()
                    .min_h(Density::Read.control())
                    .child(kit::text::group_label(
                        "Included automatically",
                        root.app.campaign_content.needed_count(),
                    )),
            );
    // The needed entries that hold the search's words, as a key list: a frame makes only the
    // rows in view (`needed_found` keeps the matches for the words); a press on a row and Enter
    // on the active row open it alike.
    let found = root.app.campaign_content.needed_found();
    let count = found.len();
    let row_height = Density::Glance.row() + XS;
    let index = root.pages.campaigns.needed_index.of(&found, |ids| {
        ids.iter()
            .map(|id| Some(SharedString::from(id.to_string())))
            .collect()
    });
    let act_found = found.clone();
    let keys = kit::Keys::new(
        count,
        root.pages.campaigns.needed.page(row_height, 1),
        |root: &mut SplatRoot| &mut root.pages.campaigns.needed,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(entry) = root.app.campaign_content.needed_row(&act_found, row) {
                root.app.campaign_content.open_in_lookup(entry.id);
                cx.notify();
            }
        },
    )
    .row_menus(
        move |_| index.clone(),
        |id| id.parse().ok(),
        |root, id| {
            root.app
                .campaign_content
                .needed_users(id)
                .into_iter()
                .map(|(user, name)| {
                    kit::RowCommand::menu(
                        format!("Open {name}"),
                        move |root: &mut SplatRoot, _, cx| {
                            root.app.campaign_content.open_in_lookup(user);
                            cx.notify();
                        },
                    )
                })
                .collect()
        },
    );
    let field = search(
        root,
        id("needed_entry_search", active.id),
        "Find a needed entry",
        cx,
    );
    column = column.child(keys.field(field, cx));
    let row_keys = keys.clone();
    if count == 0 {
        let words = if root.app.campaign_content.needed_count() == 0 {
            "No other entries are needed.".to_owned()
        } else {
            crate::design::no_matches("entries")
        };
        return column.child(kit::help(words)).into_any_element();
    }
    let list = keys.fill(
        ElementId::Name(SharedString::from(format!("needed_entries-{}", active.id))),
        "Needed entries",
        root,
        kit::virtual_list::visible_rows(cx, move |root: &mut SplatRoot, at, _, cx| {
            let active = row_keys.active(root);
            let row = root.app.campaign_content.needed_row(&found, at)?;
            let c = colors();
            Some(
                Row::new(
                    id("content-needed-row", row.id),
                    format!("{} · {}", row.name, row.detail),
                )
                .bind(&row_keys, at, cx.weak_entity())
                .height(row_height)
                .selected(active == Some(at))
                .child(
                    kit::list::two_lines(
                        kit::text::one_line(Type::Body, c.text, row.name),
                        kit::text::one_line(Type::Small, c.muted, row.detail.clone())
                            .id(id("content-needed-detail", row.id))
                            .with_tooltip(row.detail),
                    )
                    .flex_initial(),
                ),
            )
        }),
        cx,
    );
    column
        .size_full()
        .min_h_0()
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

fn package_column(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    width: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(view) = root.app.campaign_content.package_view() else {
        return div().into_any_element();
    };
    let (campaign, module) = (active.id, view.id);
    let ids = root.app.campaign_content.entry_ids();
    let count = ids.len();
    let state = match (view.count, view.all, view.chosen) {
        (0, true, _) => "No entries yet. Future additions included.",
        (_, true, _) => "Whole package, including future additions",
        (_, _, true) => "Current choices only",
        _ if view.required > 0 => "Required entries only",
        _ => "Not used",
    };
    let mut head = kit::wrapping_row()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::text::group_label(view.name.clone(), view.count))
        .child(kit::secondary_text(state));
    if !root.app.campaign_content.search_words().is_empty() {
        head = head.child(kit::secondary_text(format!(
            "{count} of {} match",
            view.count
        )));
    }
    if !view.all {
        head = head.child(
            Button::secondary("content-choose-all", "Choose whole package")
                .density(Density::Read)
                .hint("Every entry, including future additions")
                .on_click(kit::clicked(cx, move |root| {
                    root.app
                        .campaign_content
                        .toggle_package(campaign, module, true);
                })),
        );
    }
    head = head.child(
        Button::quiet("content-choose-none", "Clear whole package")
            .density(Density::Read)
            .blocked((!view.chosen).then_some("Nothing here is chosen."))
            .on_click(kit::clicked(cx, move |root| {
                root.app
                    .campaign_content
                    .toggle_package(campaign, module, false);
            })),
    );
    // Enter and the name inspect. Space and the checkbox change the choice.
    // The index is made again only for a new list of entries (`entry_ids` keeps it).
    let index = root.pages.campaigns.entries_index.of(&ids, |ids| {
        ids.iter()
            .map(|id| Some(SharedString::from(id.to_string())))
            .collect()
    });
    let acted = ids.clone();
    let toggled = ids.clone();
    let keys = kit::Keys::new(
        count,
        root.pages.campaigns.entries.page(Density::Scan.row(), 1),
        |root: &mut SplatRoot| &mut root.pages.campaigns.entries,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(&entry) = acted.get(row) {
                root.app.campaign_content.open_in_lookup(entry);
                cx.notify();
            }
        },
    )
    .toggle_on_space(move |root, row, _, cx| {
        let content = &mut root.app.campaign_content;
        if let Some(entry) = toggled.get(row).and_then(|&id| content.entry_row(id)) {
            content.toggle_entry(module, entry.id, !entry.checked);
            cx.notify();
        }
    })
    .row_menus(
        move |_| std::rc::Rc::clone(&index),
        |id| id.parse().ok(),
        |root, entry| {
            if root.app.campaign_content.entry_row(entry).is_none() {
                return Vec::new();
            }
            vec![kit::RowCommand::keyed(
                kit::RowAction::Beside,
                "Open in Lookup",
                move |root: &mut SplatRoot, _, cx| {
                    root.app.campaign_content.open_in_lookup(entry);
                    cx.notify();
                },
            )]
        },
    );
    let field = search(
        root,
        id("package_entry_search", module),
        "Find an entry in this package",
        cx,
    );
    let column = kit::v_flex()
        .gap(XS)
        .size_full()
        .min_h_0()
        .child(head)
        .child(keys.field(field, cx));
    if count == 0 {
        let words = if view.count == 0 {
            "No entries yet.".to_owned()
        } else {
            crate::design::no_matches("entries")
        };
        return column
            .when(view.count != 0 || !view.all, |column| {
                column.child(kit::help(words))
            })
            .into_any_element();
    }
    let row_keys = keys.clone();
    let show_source = width >= crate::gui::theme::LIST_MEASURE;
    let width = width.min(crate::gui::theme::READER_MEASURE * 2.0);
    let list = keys.fill(
        ElementId::Name(SharedString::from(format!("package_entries-{module}"))),
        "Entries in this package",
        root,
        kit::virtual_list::visible_rows(cx, move |root: &mut SplatRoot, at, _, cx| {
            let row = root.app.campaign_content.entry_row(ids[at])?;
            let entry = row.id;
            let click = row_keys.clone();
            let check = Checkbox::new(id("content-entry", entry), "", row.checked)
                .name(format!("Use {}", row.name))
                .blocked(row.locked)
                .on_click(cx.listener(move |root, _, window, cx| {
                    cx.stop_propagation();
                    click.track_active(root, at);
                    root.app
                        .campaign_content
                        .toggle_entry(module, entry, !row.checked);
                    root.pages.campaigns.entries.focus(window, cx);
                    cx.notify();
                }));
            let required = row.needed.is_some();
            let detail = match row.needed {
                Some(needed) if !row.subtitle.is_empty() => format!("{} · {needed}", row.subtitle),
                Some(needed) => needed,
                None => row.subtitle,
            };
            let c = colors();
            Some(
                Row::new(id("content-entry-name", entry), row.name.clone())
                    .height(Density::Scan.row())
                    .bind(&row_keys, at, cx.weak_entity())
                    .selected(row_keys.active(root) == Some(at))
                    .child(check)
                    .child(
                        kit::h_flex()
                            .gap(S)
                            .flex_1()
                            .min_w_0()
                            .max_w(width)
                            .child(
                                kit::text::one_line(Type::Body, c.text, row.name.clone())
                                    .min_w_0()
                                    // A long list of users must leave the entry identifiable.
                                    .when(required, |title| {
                                        let share = if show_source { 0.4 } else { 0.6 };
                                        title.flex_shrink_0().max_w(gpui::relative(share))
                                    })
                                    .id(id("content-entry-title", entry))
                                    .with_tooltip(row.name),
                            )
                            .child(
                                kit::text::one_line(Type::Small, c.muted, detail.clone())
                                    .min_w_0()
                                    .id(id("content-entry-subtitle", entry))
                                    .with_tooltip(detail),
                            )
                            .children(show_source.then(|| {
                                let source =
                                    kit::text::path_line(Type::Small, c.muted, row.path.clone())
                                        .ml_auto()
                                        .min_w(width / 3.0)
                                        .max_w(width * 0.6)
                                        .id(id("content-entry-file", entry))
                                        .with_tooltip(row.path);
                                kit::target(source, format!("id:content-entry-file-{entry}"))
                            })),
                    ),
            )
        }),
        cx,
    );
    column
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}
