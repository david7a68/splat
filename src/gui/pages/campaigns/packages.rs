//! Campaign → Packages: the
//! save row of the package choices, the issues, then the package list beside the chosen
//! package's entries (or `Needed by your entries`), and the page's footer.
use crate::campaign_content::view::{APPLY_HINT, Ready, RepairRow, Review, SaveBar};
use crate::gui::kit::{
    self, Button, Checkbox, Message, Pane, Row, Section, TextField, Tone, WithTooltip as _,
};
use crate::gui::theme::{Density, L, LIST_MEASURE, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::*, px,
};
use gpui_component::scroll::ScrollableElement;

fn id(prefix: &str, uuid: uuid::Uuid) -> ElementId {
    ElementId::Name(SharedString::from(format!("{prefix}-{uuid}")))
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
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
            return kit::body_text("Select a campaign first.").into_any_element();
        }
        Ready::PreviousUnsaved => {
            return kit::v_flex()
                .gap(XS)
                .child(kit::heading(kit::Heading::Section("Unsaved campaign content"), true))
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
        }
        Ready::Page(active) => active,
    };
    let open = root.pages.campaigns.repairs_open.clone();
    let lines = root
        .app
        .campaign_content
        .footer_lines(&root.app.campaigns, &active, &|path| open.contains(path));
    let footer_active = active.clone();
    let scope = kit::UndoScope::new("campaign-content");
    let footer = kit::messages::lines(
        "campaign-content-footer",
        &scope,
        lines,
        kit::messages::handler(cx, move |root, press, _, cx| {
            let crate::gui::SplatRoot { app, ctx, .. } = root;
            app.campaign_content
                .footer_press(ctx, &app.campaigns, &footer_active, press);
            cx.notify();
        }),
    );
    // Give the entries their own list measure. The save and repair rows share their edge.
    let room = super::content_width(root.page_width(window, cx));
    let width = modules_column().width(room, cx) + M + LIST_MEASURE;
    let mut column = kit::v_flex().w(room.min(width)).pb(L);
    let (bar, rows, target) = saves(root);
    if let Some(bar) = &bar {
        column = column.child(save_bar(bar, target == SaveTarget::Selections, &active, cx));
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
                                .write_campaign_now(&app.campaigns, &write);
                        },
                    )),
                );
            }
            column = column.child(message);
        }
        if let Some(words) = reconcile {
            column = column.child(Message::new(Tone::Error, words));
        }
    }
    column = column.children(repairs(rows, target, &active, window, cx));
    if missing_folder {
        // A moved folder is the usual cause: choosing where it is now comes first. The choice
        // opens the details form on Link and folder with that folder, for Save details.
        let (moved, folder) = (active.clone(), active.clone());
        column = column.child(
            Message::new(Tone::Error, "The campaign folder is missing.")
                .detail(kit::secondary_text(active.path.display().to_string()))
                .action(
                    Button::secondary("content-choose-folder", "Choose its new folder…").on_click(
                        kit::clicked(cx, move |root| {
                            let campaigns = &mut root.app.campaigns;
                            campaigns.start_edit(&moved, true);
                            campaigns.browse_folder();
                            campaigns.details_edited();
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
                .child(kit::body_text("Loading campaign content…")),
        );
    } else {
        column = column.children(review(root, &active, cx));
        column = column.children(issues(root, &active, cx));
        if bar.is_some() {
            column = column
                .child(kit::rule())
                .child(lists(root, &active, room, window, cx));
        }
    }
    let mut pane = Pane::new("campaign-content")
        .flush()
        .scope(&scope)
        .child(column);
    for line in footer {
        pane = pane.footer(line);
    }
    gpui::div()
        .id("campaign-content-keys")
        .key_context("CampaignPackages")
        .size_full()
        .child(pane)
        .into_any_element()
}

/// Add package opens Manage packages in the Library, which explains what a package is.
fn sources(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> gpui::Div {
    kit::h_flex()
        .justify_between()
        .child(kit::label("Sources", 0))
        .child(
            Button::quiet("content-add-package", "Add package…")
                .blocked(root.app.library.page_locked())
                .density(Density::Read)
                .hint("Opens Manage packages in the Library")
                .on_click(cx.listener(|root, _, _, cx| {
                    if root.app.library.page_locked().is_some() {
                        return;
                    }
                    if !root.app.library.forms().0 {
                        root.app.library.toggle_package_form();
                    }
                    root.show_page(crate::Page::Library, cx);
                })),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveTarget {
    Repair(usize),
    Selections,
    Nothing,
}

/// Resolve the key by the visible form's identity before checking its validity.
/// A closed repair is never a candidate. Two pending forms need focus.
fn saves(root: &mut SplatRoot) -> (Option<SaveBar>, Vec<RepairRow>, SaveTarget) {
    let open = &root.pages.campaigns.repairs_open;
    let content = &mut root.app.campaign_content;
    let bar = content.save_bar();
    let rows = content.repair_rows(&|path| open.contains(path));
    let selections = bar.iter().map(|bar| {
        let state = bar.state();
        (
            SaveTarget::Selections,
            state.discard_shown() || state.can_save(),
            crate::SettingsForm::Packages.id(),
        )
    });
    let repairs = rows.iter().enumerate().filter_map(|(at, row)| {
        let state = row.state.as_ref()?;
        Some((
            SaveTarget::Repair(at),
            state.discard_shown(),
            row.path.as_str(),
        ))
    });
    let target = root
        .pages
        .save
        .owner(selections.chain(repairs))
        .unwrap_or(SaveTarget::Nothing);
    (bar, rows, target)
}

pub(super) fn save_key(root: &mut SplatRoot, active: &crate::persistence::Campaign) {
    let (_, rows, target) = saves(root);
    let crate::gui::SplatRoot { app, ctx, .. } = root;
    match target {
        SaveTarget::Repair(at) => {
            if rows[at]
                .state
                .as_ref()
                .is_some_and(|state| state.can_save())
            {
                app.campaign_content
                    .save_repair(ctx, &app.campaigns, active, &rows[at].path)
            }
        }
        SaveTarget::Selections => app.campaign_content.save_now(),
        SaveTarget::Nothing => {}
    }
}

/// The invalid notes in repair (`repair_section`): each one's message with `Repair` (or
/// `Close repair`), and under an open one its editor and save row.
fn repairs(
    rows: Vec<RepairRow>,
    target: SaveTarget,
    active: &crate::persistence::Campaign,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if rows.is_empty() {
        return None;
    }
    let mut any_open = false;
    // In short windows keep the repair actions and the first entries in view together.
    let height = (window.viewport_size().height / 3.0).min(px(320.0));
    let mut column = kit::v_flex().w_full();
    for (at, row) in rows.into_iter().enumerate() {
        let toggle_path = row.path.clone();
        column = column.child(
            div().pb(S).child(
                Message::new(Tone::Error, row.words).action(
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
        let lock = state.lock_reason();
        let blocked = state.save_blocked().map(str::to_owned);
        let primary = target == SaveTarget::Repair(at)
            && state.save_weight() == crate::design::save_row::SaveWeight::Primary;
        let save = Button::primary_when(primary, ("content-repair-save", at), "Save repaired note")
            .density(Density::Read)
            .key_when("Ctrl+S", target == SaveTarget::Repair(at))
            .blocked(blocked);
        let (edit_path, save_path, discard_path) =
            (row.path.clone(), row.path.clone(), row.path.clone());
        let (edit_active, save_active, discard_active) =
            (active.clone(), active.clone(), active.clone());
        let form =
            kit::v_flex()
                .key_context(super::super::save::scope(row.path.clone()))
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
                        .name(crate::world::repair::editor_name(&row.path))
                        .mono()
                        .fill()
                        .on_change(crate::gui::kit::on_edit(cx, move |root, words: &str| {
                            root.app
                                .campaign_content
                                .edit_repair(&edit_active, &edit_path, words);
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
                                        root.app
                                            .campaign_content
                                            .discard_repair(&discard_active, &discard_path);
                                    })),
                            )
                        })
                        .children(lock.map(kit::secondary_text))
                        .child(div().flex_1())
                        .child(save.on_click(kit::clicked(cx, move |root| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content.save_repair(
                                ctx,
                                &app.campaigns,
                                &save_active,
                                &save_path,
                            );
                        }))),
                );
        column = column.child(form);
    }
    if any_open {
        column = column.child(kit::gap(L));
    }
    Some(column.into_any_element())
}

/// The save row: the choices' state and Discard, Reload from disk, why Save waits, and
/// `Save selections`.
fn save_bar(
    bar: &SaveBar,
    owns_key: bool,
    active: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = bar.state();
    let mut row = kit::SaveRow::new(crate::SettingsForm::Packages, "Save selections", &state)
        .shared_key(owns_key)
        .on_save(kit::clicked(cx, |root| {
            root.app.campaign_content.save_now();
        }))
        .on_discard(kit::clicked(cx, |root| {
            root.app.campaign_content.discard_choices();
        }));
    if state.word() == crate::design::save_row::SaveWord::NoChanges {
        let reload = active.clone();
        row = row.reload(
            Button::quiet("content-reload", "Reload from disk")
                .icon(icons::REFRESH)
                .density(Density::Read)
                .blocked(
                    bar.reload_blocked
                        .then_some("Save or discard your changes first."),
                )
                .on_click(kit::clicked(cx, move |root| {
                    let crate::gui::SplatRoot { app, ctx, .. } = root;
                    app.campaign_content
                        .reload_now(ctx, &app.campaigns, &reload);
                    // A sync can remove a member while Splat keeps focus. Library
                    // counts missing links with Lookup’s index.
                    app.lookup.check_files();
                })),
        );
    }
    div()
        .key_context(super::super::save::scope(
            crate::SettingsForm::Packages.id(),
        ))
        .child(row)
        .into_any_element()
}

/// The most rows the review shows whole; a longer one builds only the rows in view.
const SHORT_REVIEW: usize = 6;

#[cfg(test)]
thread_local! {
    /// How many review rows were built (tests).
    pub(super) static REVIEW_ROWS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One row of the review: a box for a change that can apply, or its words and why it cannot.
fn review_row(
    rows: &crate::campaign_content::view::ReviewRows,
    at: usize,
    entity: &gpui::Entity<SplatRoot>,
) -> AnyElement {
    #[cfg(test)]
    REVIEW_ROWS_BUILT.with(|built| built.set(built.get() + 1));
    let row = &rows.rows[at];
    let element = match &row.blocked {
        Some(reason) => kit::secondary_text(format!("{}. Not available: {reason}", row.words))
            .into_any_element(),
        None => {
            let (key, chosen, entity) = (row.key.clone(), row.chosen, entity.clone());
            Checkbox::new(("content-review", at), row.words.clone(), chosen)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |root, cx| {
                        root.app.campaign_content.choose_change(&key, !chosen);
                        cx.notify();
                    });
                })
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
    active: &crate::persistence::Campaign,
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
    // A short review shows every row; a long one builds only the rows in view, at their own
    // heights, in a list as high as the short one may grow.
    let entity = cx.entity();
    let list = if rows.rows.len() <= SHORT_REVIEW {
        kit::v_flex()
            .children((0..rows.rows.len()).map(|at| review_row(&rows, at, &entity)))
            .into_any_element()
    } else {
        // A tick words the rows again but moves none: the list and its scroll stay.
        let same = |made: &crate::campaign_content::view::ReviewRows| {
            std::ptr::eq(made, &*rows)
                || (made.rows.len() == rows.rows.len()
                    && made
                        .rows
                        .iter()
                        .zip(&rows.rows)
                        .all(|(a, b)| a.key == b.key && a.blocked == b.blocked))
        };
        let state = match &mut root.pages.campaigns.review_list {
            Some((made, state)) if same(made) => {
                *made = rows.clone();
                state.clone()
            }
            _ => {
                let state =
                    gpui::ListState::new(rows.rows.len(), gpui::ListAlignment::Top, px(110.0));
                root.pages.campaigns.review_list = Some((rows.clone(), state.clone()));
                state
            }
        };
        let shown = rows.clone();
        div()
            .h(px(220.0))
            .child(kit::virtual_list::measured_column(
                "content-review-rows",
                &state,
                move |at, _, _| review_row(&shown, at, &entity),
            ))
            .into_any_element()
    };
    let applied = active.clone();
    Some(
        kit::v_flex()
            .gap(XS)
            .pb(S)
            .child(kit::heading(
                kit::Heading::Section("Campaign package: changes to review"),
                true,
            ))
            .child(
                div()
                    .id("content-review-list")
                    .max_h(px(220.0))
                    .overflow_y_scrollbar()
                    .child(list),
            )
            .child(
                kit::wrapping_row()
                    .gap(S)
                    .child(
                        Button::secondary("content-review-apply", apply)
                            .density(Density::Read)
                            .hint(APPLY_HINT)
                            .blocked(refusal)
                            .on_click(kit::clicked(cx, move |root| {
                                let crate::gui::SplatRoot { app, ctx, .. } = root;
                                app.campaign_content
                                    .apply_changes(ctx, &app.campaigns, &applied);
                            })),
                    )
                    .child(kit::help(refusal.unwrap_or(
                        "Saving selections leaves these changes for review.",
                    ))),
            )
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
    if !issues.shown {
        if issues.flags.is_empty() {
            return None;
        }
        let flags: Vec<AnyElement> = issues
            .flags
            .into_iter()
            .enumerate()
            .map(|(at, f)| flag(f, at, cx))
            .collect();
        return Some(kit::v_flex().gap(XS).children(flags).into_any_element());
    }
    let flagged = !issues.flags.is_empty();
    let open = root.pages.campaigns.issues_open[usize::from(flagged)].unwrap_or(flagged);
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
        for (entry, name) in issues.affected {
            section = section.child(
                kit::Link::new(id("content-open-affected", entry), format!("Open {name}"))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.campaign_content.open_in_lookup(entry);
                    })),
            );
        }
    }
    Some(section.into_any_element())
}

/// The package list, left; the chosen package's entries or `Needed by your entries`, right.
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
    // The packages and `Needed by your entries` as one key list (`kit::Keys`): Up and Down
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
    .rows(
        move |_| std::rc::Rc::clone(&index),
        move |root, id| package_commands(root, campaign, id),
    );
    let mut items = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let module = row.id;
        let checked = row.checked;
        let detail = match row.mark {
            Some((icon, _)) => kit::flex_row()
                .gap(XS)
                .child(kit::icon(icon, Type::Small, c.result.warning))
                .child(kit::text::one_line(
                    Type::Small,
                    c.muted,
                    row.detail.clone(),
                )),
            None => kit::text::one_line(Type::Small, c.muted, row.detail.clone()),
        };
        let spoken = match row.mark {
            Some((_, words)) => format!("{} · {words} · {}", row.name, row.detail),
            None => format!("{} · {}", row.name, row.detail),
        };
        let mixed = row.indeterminate;
        let press = keys.clone();
        items.push(
            kit::v_flex()
                .child(
                    kit::h_flex()
                        .gap(XS)
                        .child(
                            Checkbox::new(id("content-use", module), "", checked)
                                .name(format!("Use {}", row.name))
                                .mixed(mixed)
                                .on_click(kit::clicked(cx, move |root| {
                                    root.app
                                        .campaign_content
                                        .toggle_package(campaign, module, !checked);
                                })),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Row::new(id("content-package", module), spoken)
                                    .listed(press.listed())
                                    .height(Density::Glance.row() + XS)
                                    .selected(row.selected)
                                    .on_click(cx.listener(move |root, _, window, cx| {
                                        press.act(root, at, window, cx);
                                    }))
                                    .child(
                                        kit::v_flex()
                                            .min_w_0()
                                            .child(kit::text::one_line(
                                                if row.selected {
                                                    Type::Strong
                                                } else {
                                                    Type::Body
                                                },
                                                c.text,
                                                row.name.clone(),
                                            ))
                                            .child(detail),
                                    ),
                            ),
                        ),
                )
                .children(
                    row.note
                        .clone()
                        .map(|note| div().pl(px(48.0)).child(kit::secondary_text(note))),
                )
                .into_any_element(),
        );
    }
    let press = keys.clone();
    let at = rows.len();
    items.push(
        kit::v_flex()
            .child(kit::rule())
            .child(
                kit::two_line_row(
                    "content-needed",
                    "Needed by your entries",
                    if needed == 0 {
                        String::new()
                    } else {
                        crate::design::count(needed, "entry", "entries")
                    },
                    needed_shown,
                )
                .listed(press.listed())
                .height(Density::Glance.row() + XS)
                .on_click(cx.listener(move |root, _, window, cx| {
                    press.act(root, at, window, cx);
                })),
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
        package_column(root, active, cx)
    };
    kit::flex_row()
        .key_context(super::super::save::scope(
            crate::SettingsForm::Packages.id(),
        ))
        .w_full()
        .gap(M)
        .pt(XS)
        // The rows end clear of the splitter, which stands half over the column's edge.
        .child(
            modules_column().render(
                room,
                div()
                    .pr(crate::gui::theme::SPLITTER_WIDTH / 2.0)
                    .child(left),
                window,
                cx,
            ),
        )
        .child(div().flex_1().min_w_0().child(right))
        .into_any_element()
}

/// The id of `Needed by your entries` in the packages' key list.
const NEEDED_ROW: &str = "needed";

/// What a package's row does from its menu: use the package, or stop, as its box does. `Needed
/// by your entries` has no command.
fn package_commands(
    root: &mut SplatRoot,
    campaign: uuid::Uuid,
    id: &str,
) -> Vec<kit::RowCommand<SplatRoot>> {
    let Ok(module) = id.parse::<uuid::Uuid>() else {
        return Vec::new();
    };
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
    TextField::search_for(
        field,
        root.app.campaign_content.search_words().to_owned(),
        name,
        "Find an entry…",
        cx,
        |root, words| {
            root.app.campaign_content.set_search(words);
            root.pages.campaigns.needed.reset();
        },
    )
}

/// The needed list's greatest height, in rows.
const NEEDED_ROWS: usize = 14;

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
                    .child(kit::label(
                        "Needed by your entries",
                        root.app.campaign_content.needed_count(),
                    )),
            );
    // The needed entries that hold the search's words, as a key list: a frame makes only the
    // rows in view (`needed_found` keeps the matches for the words); a press on a row and Enter
    // on the active row open it alike.
    let found = root.app.campaign_content.needed_found();
    let count = found.len();
    let row_height = Density::Glance.row() + XS;
    let act_found = found.clone();
    let keys = kit::Keys::new(
        count,
        NEEDED_ROWS,
        |root: &mut SplatRoot| &mut root.pages.campaigns.needed,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(entry) = root.app.campaign_content.needed_row(&act_found, row) {
                root.app.campaign_content.open_in_lookup(entry.id);
                cx.notify();
            }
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
    let list = keys.list(
        ElementId::Name(SharedString::from(format!("needed_entries-{}", active.id))),
        "Needed entries",
        root,
        row_height,
        move |root, at, _, _| {
            let active = row_keys.active(root);
            let row = root.app.campaign_content.needed_row(&found, at)?;
            let c = colors();
            Some(
                Row::new(
                    id("content-needed-row", row.id),
                    format!("{} · {}", row.name, row.detail),
                )
                .selected(active == Some(at))
                .child(
                    kit::v_flex()
                        .min_w_0()
                        .child(kit::text::one_line(Type::Body, c.text, row.name))
                        .child(kit::text::one_line(Type::Small, c.muted, row.detail)),
                ),
            )
        },
        cx,
    );
    column.child(list).into_any_element()
}

fn package_column(
    root: &mut SplatRoot,
    _: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(view) = root.app.campaign_content.package_view() else {
        return div().into_any_element();
    };
    let module = view.id;
    let mut head = kit::wrapping_row()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::label(view.name.clone(), view.count))
        .child(kit::secondary_text(if view.all {
            "Whole package, with future additions"
        } else {
            "Chosen entries only"
        }));
    if !view.all {
        head = head.child(
            Button::secondary("content-choose-all", view.choose_all)
                .density(Density::Read)
                .hint("Every entry, including future additions")
                .on_click(kit::clicked(cx, move |root| {
                    root.app.campaign_content.choose_all(module);
                })),
        );
    }
    head = head.child(
        Button::quiet("content-choose-none", "Choose none")
            .density(Density::Read)
            .blocked((!view.chosen).then_some("Nothing here is chosen."))
            .on_click(kit::clicked(cx, move |root| {
                root.app.campaign_content.choose_none(module);
            })),
    );
    let ids = root.app.campaign_content.entry_ids();
    let count = ids.len();
    // The entries as a key list (`kit::Keys`): Up and Down move, Enter or Space uses the entry
    // or stops (its box), and Ctrl+click, a middle click or the row's menu opens it in Lookup.
    // The index is made again only for a new list of entries (`entry_ids` keeps it).
    let index = root.pages.campaigns.entries_index.of(&ids, |ids| {
        ids.iter()
            .map(|id| Some(SharedString::from(id.to_string())))
            .collect()
    });
    let acted = std::sync::Arc::clone(&ids);
    let keys = kit::Keys::new(
        count,
        count.clamp(4, 14),
        |root: &mut SplatRoot| &mut root.pages.campaigns.entries,
        move |root: &mut SplatRoot, row, _, cx| {
            let Some(entry) = acted
                .get(row)
                .and_then(|&id| root.app.campaign_content.entry_row(id))
            else {
                return;
            };
            if entry.locked.is_none() {
                root.app
                    .campaign_content
                    .toggle_entry(module, entry.id, !entry.checked);
                cx.notify();
            }
        },
    )
    .rows(
        move |_| std::rc::Rc::clone(&index),
        |root, id| {
            let Ok(entry) = id.parse::<uuid::Uuid>() else {
                return Vec::new();
            };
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
    // Each row holds its box and its link, so the list draws the rows as they are (`list_of`).
    let list = keys.list_of(
        ElementId::Name(SharedString::from(format!("package_entries-{module}"))),
        "Entries in this package",
        root,
        px(30.0),
        kit::virtual_list::visible_rows(cx, move |root, at, _, cx| {
            let row = root.app.campaign_content.entry_row(ids[at])?;
            let row = &row;
            let (entry, checked) = (row.id, row.checked);
            let mut check = Checkbox::new(id("content-entry", entry), "", checked)
                .name(format!("Use {}", row.name));
            if let Some(reason) = &row.locked {
                check = check.blocked(Some(reason.clone()));
            } else {
                check = check.on_click(kit::clicked(cx, move |root| {
                    root.app
                        .campaign_content
                        .toggle_entry(module, entry, !checked);
                }));
            }
            Some(
                kit::h_flex()
                    .gap(S)
                    .h(px(30.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(check)
                    .child(
                        kit::Link::new(id("content-entry-name", entry), row.name.clone())
                            .cut()
                            .hint(row.name.clone())
                            .on_click(kit::clicked(cx, move |root| {
                                root.app.campaign_content.open_in_lookup(entry);
                            })),
                    )
                    .child(
                        kit::text::one_line(Type::Small, colors().muted, row.subtitle.clone())
                            .min_w_0()
                            .id(id("content-entry-subtitle", entry))
                            .with_tooltip(row.subtitle.clone()),
                    )
                    .children(row.needed.clone().map(|needed| {
                        let words = if row.subtitle.is_empty() {
                            needed
                        } else {
                            format!("· {needed}")
                        };
                        kit::text::one_line(Type::Small, colors().document.read_only, words.clone())
                            .flex_1()
                            .min_w_0()
                            .id(id("content-entry-needed", entry))
                            .with_tooltip(words)
                    })),
            )
        }),
        cx,
    );
    kit::v_flex()
        .gap(XS)
        .child(head)
        .child(search(
            root,
            id("package_entry_search", module),
            "Find an entry in this package",
            cx,
        ))
        .child(list)
        .into_any_element()
}
