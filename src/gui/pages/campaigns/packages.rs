//! Campaign → Packages: the
//! save row of the package choices, the issues, then the package list beside the chosen
//! package's entries (or `Needed by your entries`), and the page's footer.
use crate::campaign_content::view::{APPLY_HINT, Ready, Review, SaveBar};
use crate::gui::kit::{self, Button, Checkbox, Message, Pane, Row, Section, TextField, Tone};
use crate::gui::pages::settings;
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
        let ready = app.campaign_content.prepare(ctx, &app.campaigns);
        if std::mem::take(&mut app.campaign_content.open_run_settings) {
            app.set_campaign_tab(crate::CampaignTab::RunSettings);
        }
        ready
    };
    let active = match ready {
        Ready::NoCampaign => {
            return kit::text(Type::Body, c.text, "Select a campaign first.").into_any_element();
        }
        Ready::PreviousUnsaved => {
            return div()
                .flex()
                .flex_col()
                .gap(XS)
                .child(kit::heading(kit::Heading::Section("Unsaved campaign content"), true))
                .child(kit::text(
                    Type::Body,
                    c.text,
                    "The previous campaign still has pending changes. Select it again to save them, or discard and switch.",
                ))
                .child(
                    Button::destructive("content-discard-switch", "Discard and switch campaign")
                        .on_click(cx.listener(|root, _, _, cx| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content
                                .discard_and_switch(ctx, &app.campaigns);
                            cx.notify();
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
        settings::on_press(cx, move |root, press, cx| {
            let crate::gui::SplatRoot { app, ctx, .. } = root;
            app.campaign_content
                .footer_press(ctx, &app.campaigns, &footer_active, press);
            cx.notify();
        }),
    );
    let mut column = div().flex().flex_col().w_full().max_w(LIST_MEASURE).pb(L);
    if let Some(bar) = root.app.campaign_content.save_bar() {
        column = column.child(save_bar(bar, &active, cx));
    }
    if root.app.campaign_content.errors_are_content() {
        let (error, reconcile) = root
            .app
            .campaign_content
            .content_errors(&root.app.campaigns, &active);
        if let Some((words, action)) = error {
            let mut message = Message::new(Tone::Error, words);
            if let Some(action) = action {
                let write = active.clone();
                message = message.action(
                    Button::secondary("content-write-campaign", action).on_click(cx.listener(
                        move |root, _, _, cx| {
                            let app = &mut root.app;
                            app.campaign_content
                                .write_campaign_now(&app.campaigns, &write);
                            cx.notify();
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
    column = column.children(repairs(root, &active, cx));
    if !active.path.exists() {
        // A moved folder is the usual cause: choosing where it is now comes first. The choice
        // opens the details form on Link and folder with that folder, for Save details.
        let (moved, folder) = (active.clone(), active.clone());
        column = column.child(
            Message::new(Tone::Error, "The campaign folder is missing.")
                .action(
                    Button::secondary("content-choose-folder", "Choose its new folder…").on_click(
                        cx.listener(move |root, _, _, cx| {
                            let campaigns = &mut root.app.campaigns;
                            campaigns.start_edit(&moved, true);
                            campaigns.browse_folder();
                            campaigns.details_edited();
                            root.app.set_campaign_tab(crate::CampaignTab::Link);
                            cx.notify();
                        }),
                    ),
                )
                .action(
                    Button::quiet("content-create-folder", "Create campaign folder").on_click(
                        cx.listener(move |root, _, _, cx| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content
                                .create_folder(ctx, &app.campaigns, &folder);
                            cx.notify();
                        }),
                    ),
                ),
        );
    }
    if root.app.campaign_content.loading() {
        column = column.child(
            div()
                .flex()
                .flex_row()
                .gap(S)
                .child(kit::icon(icons::BUSY, Type::Body, c.connection.busy))
                .child(kit::text(Type::Body, c.text, "Loading campaign content…")),
        );
    } else {
        column = column.children(review(root, &active, cx));
        column = column.children(issues(root, &active, cx));
        if root.app.campaign_content.save_bar().is_some() {
            column = column
                .child(kit::rule())
                .child(add_package(cx))
                .child(lists(root, &active, window, cx));
        }
    }
    let mut pane = Pane::new("campaign-content")
        .flush()
        .scope(&scope)
        .child(column);
    for line in footer {
        pane = pane.footer(line);
    }
    // Ctrl+S saves the open repair that can save, else the package choices (`save_shortcut`):
    // the root's one owner calls it wherever the keyboard is (`SplatRoot::save`).
    gpui::div()
        .id("campaign-content-keys")
        .key_context("CampaignPackages")
        .size_full()
        .child(pane)
        .into_any_element()
}

/// What a package is, in the Library's words (one owner: `PACKAGE_MEANS`), and the step that
/// adds one: `Add package…` opens Manage packages in the Library.
fn add_package(cx: &mut Context<SplatRoot>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(XS)
        .pt(S)
        .child(kit::help(crate::library::presentation::PACKAGE_MEANS))
        .child(
            Button::quiet("content-add-package", "Add package…")
                .icon(icons::ADD)
                .line_start()
                .hint("Opens Manage packages in the Library")
                .on_click(cx.listener(|root, _, _, cx| {
                    if !root.app.library.forms().0 {
                        root.app.library.toggle_package_form();
                    }
                    root.show_page(crate::Page::Library, cx);
                })),
        )
        .into_any_element()
}

/// Ctrl+S on Packages: the first open repair whose Save can write, else `Save selections`
/// while no repair stands (`save_shortcut`, `save_key`).
pub(super) fn save_key(root: &mut SplatRoot, active: &crate::persistence::Campaign) {
    let open = root.pages.campaigns.repairs_open.clone();
    let open_of = |path: &str| open.contains(path);
    let content = &root.app.campaign_content;
    let owner = content.repair_owner(&open_of);
    let repair = content
        .repair_rows(&open_of)
        .into_iter()
        .filter(|row| row.open)
        .map(|row| row.path)
        .find(|path| {
            content
                .repair_state(path, owner.as_deref())
                .is_some_and(|state| state.can_save())
        });
    let crate::gui::SplatRoot { app, ctx, .. } = root;
    match repair {
        Some(path) => app
            .campaign_content
            .save_repair(ctx, &app.campaigns, active, &path),
        // Ctrl+S saves the choices when Save selections would: not while a repair draft is
        // changed (the key is its), and not while a note of unknown content blocks Save.
        None if app
            .campaign_content
            .save_bar()
            .is_some_and(|bar| bar.dirty && bar.repair.is_none() && !bar.reload_blocked) =>
        {
            app.campaign_content.save_now()
        }
        None => {}
    }
}

/// The invalid notes in repair (`repair_section`): each one's message with `Repair` (or
/// `Close repair`), and under an open one its editor and save row.
fn repairs(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let open = root.pages.campaigns.repairs_open.clone();
    let open_of = |path: &str| open.contains(path);
    let rows = root.app.campaign_content.repair_rows(&open_of);
    if rows.is_empty() {
        return None;
    }
    let owner = root.app.campaign_content.repair_owner(&open_of);
    let mut column = div().flex().flex_col().w_full().max_w(LIST_MEASURE);
    for (at, row) in rows.into_iter().enumerate() {
        let toggle_path = row.path.clone();
        column = column.child(
            div().pb(S).child(
                Message::new(Tone::Error, row.words.clone()).action(
                    Button::secondary(
                        ("content-repair-toggle", at),
                        if row.open { "Close repair" } else { "Repair" },
                    )
                    .density(Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        let open = &mut root.pages.campaigns.repairs_open;
                        if !open.remove(&toggle_path) {
                            open.insert(toggle_path.clone());
                        }
                        cx.notify();
                    })),
                ),
            ),
        );
        if !row.open {
            continue;
        }
        let Some(state) = root
            .app
            .campaign_content
            .repair_state(&row.path, owner.as_deref())
        else {
            continue;
        };
        let word = crate::gui::kit::Status::of(&state.status());
        let discard = state.discard_shown();
        let lock = state.lock_reason();
        let blocked = state.save_blocked().map(str::to_owned);
        let primary = state.save_weight() == crate::design::save_row::SaveWeight::Primary;
        drop(state);
        let (edit_path, save_path, discard_path) =
            (row.path.clone(), row.path.clone(), row.path.clone());
        let (edit_active, save_active, discard_active) =
            (active.clone(), active.clone(), active.clone());
        column = column
            .child(kit::heading(
                kit::Heading::Group {
                    title: "Repair",
                    count: 0,
                },
                true,
            ))
            .child(
                div().h(px(320.0)).child(
                    kit::TextEditor::new(
                        ElementId::Name(SharedString::from(format!(
                            "content-repair-editor-{}",
                            row.path
                        ))),
                        row.draft.clone(),
                    )
                    .name(crate::world::repair::editor_name(&row.path))
                    .mono()
                    .fill()
                    .on_change(cx.listener(move |root, words: &str, _, cx| {
                        root.app
                            .campaign_content
                            .edit_repair(&edit_active, &edit_path, words);
                        cx.notify();
                    })),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(S)
                    .py(XS)
                    .child(kit::status(&word))
                    .when(discard, |line| {
                        line.child(
                            Button::quiet(("content-repair-discard", at), "Discard")
                                .density(Density::Read)
                                .on_click(cx.listener(move |root, _, _, cx| {
                                    root.app
                                        .campaign_content
                                        .discard_repair(&discard_active, &discard_path);
                                    cx.notify();
                                })),
                        )
                    })
                    .children(lock.map(|lock| kit::text(Type::Small, c.muted, lock)))
                    .child(div().flex_1())
                    .child(
                        if primary {
                            Button::primary(("content-repair-save", at), "Save repaired note")
                        } else {
                            Button::secondary(("content-repair-save", at), "Save repaired note")
                        }
                        .density(Density::Read)
                        .key("Ctrl+S")
                        .blocked(blocked)
                        .on_click(cx.listener(move |root, _, _, cx| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content.save_repair(
                                ctx,
                                &app.campaigns,
                                &save_active,
                                &save_path,
                            );
                            cx.notify();
                        })),
                    ),
            );
    }
    if !open.is_empty() {
        column = column.child(kit::gap(L));
    }
    Some(column.into_any_element())
}

/// The save row: the choices' state and Discard, Reload from disk, why Save waits, and
/// `Save selections`.
fn save_bar(
    bar: SaveBar,
    active: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(S)
        .py(XS);
    if bar.changed {
        row = row
            .child(kit::status(&kit::Status::new(
                icons::DRAFT,
                "Unsaved",
                c.document.unsaved,
            )))
            .child(
                Button::quiet("content-discard", "Discard")
                    .density(Density::Read)
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.app.campaign_content.discard_choices();
                        cx.notify();
                    })),
            );
    } else {
        // Its subject named: the review below has changes of its own (`Apply 1 change`).
        row = row.child(kit::status(&kit::Status::new(
            icons::OK,
            "Selections saved",
            c.muted,
        )));
    }
    if !bar.dirty {
        let reload = active.clone();
        row = row.child(
            Button::quiet("content-reload", "Reload from disk")
                .icon(icons::REFRESH)
                .density(Density::Read)
                .blocked(
                    bar.reload_blocked
                        .then_some("Save or discard your changes first."),
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    let crate::gui::SplatRoot { app, ctx, .. } = root;
                    app.campaign_content
                        .reload_now(ctx, &app.campaigns, &reload);
                    cx.notify();
                })),
        );
    }
    if let Some(reason) = bar.switch_reason {
        row = row.child(kit::text(Type::Small, c.muted, reason));
    }
    let blocked = bar
        .repair
        .clone()
        .or((!bar.dirty).then(|| "No changes to save.".to_owned()));
    row = row.child(div().flex_1()).child(
        if bar.primary {
            Button::primary("content-save", "Save selections")
        } else {
            Button::secondary("content-save", "Save selections")
        }
        .density(Density::Read)
        .key("Ctrl+S")
        .blocked(blocked)
        .on_click(cx.listener(|root, _, _, cx| {
            root.app.campaign_content.save_now();
            cx.notify();
        })),
    );
    let mut column = div().flex().flex_col().child(row);
    if let Some(reason) = bar.repair {
        column = column.child(div().flex().justify_end().child(kit::text(
            Type::Small,
            c.muted,
            reason,
        )));
    }
    column.into_any_element()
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
        Some(reason) => kit::text(
            Type::Small,
            colors().muted,
            format!("{}. Not available: {reason}", row.words),
        )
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
                div()
                    .flex()
                    .flex_row()
                    .gap(S)
                    .py(XS)
                    .child(kit::icon(icons::BUSY, Type::Body, c.connection.busy))
                    .child(kit::text(
                        Type::Body,
                        c.text,
                        "Applying changes to the campaign package…",
                    ))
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
        div()
            .flex()
            .flex_col()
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
        div()
            .flex()
            .flex_col()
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
                div().flex().child(
                    Button::secondary("content-review-apply", apply)
                        .density(Density::Read)
                        .hint(APPLY_HINT)
                        .blocked(refusal)
                        .on_click(cx.listener(move |root, _, _, cx| {
                            let crate::gui::SplatRoot { app, ctx, .. } = root;
                            app.campaign_content
                                .apply_changes(ctx, &app.campaigns, &applied);
                            cx.notify();
                        })),
                ),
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
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.app.set_campaign_tab(crate::CampaignTab::RunSettings);
                        cx.notify();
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
        return Some(
            div()
                .flex()
                .flex_col()
                .gap(XS)
                .children(flags)
                .into_any_element(),
        );
    }
    if issues.errors.is_empty() && issues.flags.is_empty() {
        return None;
    }
    let flagged = !issues.flags.is_empty();
    let open = root.pages.campaigns.issues_open[usize::from(flagged)].unwrap_or(flagged);
    let mut section = Section::new("content-issues", issues.heading.clone(), open).on_toggle(
        cx.listener(move |root, open: &bool, _, cx| {
            root.pages.campaigns.issues_open[usize::from(flagged)] = Some(*open);
            cx.notify();
        }),
    );
    if open {
        for (at, f) in issues.flags.into_iter().enumerate() {
            section = section.child(flag(f, at, cx));
        }
        for error in issues.errors {
            section = section.child(kit::text(Type::Small, colors().muted, error));
        }
        for (at, (words, repairs)) in issues.missing.into_iter().enumerate() {
            let mut message = Message::new(Tone::Warning, words);
            for (index, (label, path)) in repairs.into_iter().enumerate() {
                message = message.action(
                    Button::secondary(
                        ElementId::Name(SharedString::from(format!("content-repair-{at}-{index}"))),
                        label,
                    )
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.ctx
                            .set(crate::requests::OPEN_LIBRARY_REPAIR, path.clone());
                        cx.notify();
                    })),
                );
            }
            section = section.child(message);
        }
        for (entry, name) in issues.affected {
            section = section.child(
                kit::Link::new(id("content-open-affected", entry), format!("Open {name}"))
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.app.campaign_content.open_in_lookup(entry);
                        cx.notify();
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
pub(super) const MODULES_COLUMN: &str = "campaign_modules";

fn modules_column() -> kit::EdgeColumn {
    kit::EdgeColumn::new(
        MODULES_COLUMN,
        kit::edge::Side::Left,
        px(236.0),
        px(180.0)..=px(420.0),
    )
    .name(kit::edge::column_words(MODULES_COLUMN))
}

fn lists(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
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
            Some((icon, _)) => div()
                .flex()
                .flex_row()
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
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(XS)
                        .child(
                            Checkbox::new(id("content-use", module), "", checked)
                                .name(format!("Use {}", row.name))
                                .mixed(mixed)
                                .on_click(cx.listener(move |root, _, _, cx| {
                                    root.app
                                        .campaign_content
                                        .toggle_package(campaign, module, !checked);
                                    cx.notify();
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
                                        div()
                                            .flex()
                                            .flex_col()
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
                .children(row.note.clone().map(|note| {
                    div()
                        .pl(px(48.0))
                        .child(kit::text(Type::Small, c.muted, note))
                }))
                .into_any_element(),
        );
    }
    let press = keys.clone();
    let at = rows.len();
    items.push(
        div()
            .flex()
            .flex_col()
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
    // The list's room: the page, at most the list measure the column above keeps.
    let room = root.page_width(window, cx).min(LIST_MEASURE);
    let right = if root.app.campaign_content.needed_shown() {
        needed_column(root, active, cx)
    } else {
        package_column(root, active, cx)
    };
    div()
        .flex()
        .flex_row()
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
    TextField::new(field, root.app.campaign_content.search_words().to_owned())
        .search()
        .placeholder("Find an entry…")
        .name(name)
        .on_change(cx.listener(|root, words: &str, _, cx| {
            root.app.campaign_content.set_search(words);
            root.pages.campaigns.needed.reset();
            cx.notify();
        }))
}

/// The needed list's greatest height, in rows.
const NEEDED_ROWS: usize = 14;

fn needed_column(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut column = div().flex().flex_col().gap(XS).child(kit::heading(
        kit::Heading::Group {
            title: "Needed by your entries",
            count: root.app.campaign_content.needed_count(),
        },
        true,
    ));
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
        cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
            let c = colors();
            let active = row_keys.active(root);
            range
                .filter_map(|at| Some((at, root.app.campaign_content.needed_row(&found, at)?)))
                .map(|(at, row)| {
                    let press = row_keys.clone();
                    Row::new(
                        id("content-needed-row", row.id),
                        format!("{} · {}", row.name, row.detail),
                    )
                    .listed(press.listed())
                    .height(row_height)
                    .selected(active == Some(at))
                    .on_click(cx.listener(move |root, _, window, cx| {
                        press.act(root, at, window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(kit::text::one_line(Type::Body, c.text, row.name))
                            .child(kit::text::one_line(Type::Small, c.muted, row.detail)),
                    )
                    .into_any_element()
                })
                .collect()
        }),
        cx,
    );
    column = column.child(list);
    column.into_any_element()
}

fn package_column(
    root: &mut SplatRoot,
    _: &crate::persistence::Campaign,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(view) = root.app.campaign_content.package_view() else {
        return div().into_any_element();
    };
    let module = view.id;
    let mut head = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::label(view.name.clone(), view.count))
        .child(kit::text(
            Type::Small,
            c.muted,
            if view.all {
                "Whole package, with future additions"
            } else {
                "Chosen entries only"
            },
        ));
    if !view.all {
        head = head.child(
            Button::secondary("content-choose-all", view.choose_all)
                .density(Density::Read)
                .hint("Every entry, including future additions")
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app.campaign_content.choose_all(module);
                    cx.notify();
                })),
        );
    }
    head = head.child(
        Button::quiet("content-choose-none", "Choose none")
            .density(Density::Read)
            .blocked((!view.chosen).then_some("Nothing here is chosen."))
            .on_click(cx.listener(move |root, _, _, cx| {
                root.app.campaign_content.choose_none(module);
                cx.notify();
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
    let list = keys.list(
        ElementId::Name(SharedString::from(format!("package_entries-{module}"))),
        "Entries in this package",
        root,
        px(30.0),
        cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
            let c = colors();
            range
                .filter_map(|at| root.app.campaign_content.entry_row(ids[at]))
                .map(|row| {
                    let row = &row;
                    let (entry, checked) = (row.id, row.checked);
                    let mut check = Checkbox::new(id("content-entry", entry), "", checked)
                        .name(format!("Use {}", row.name));
                    if let Some(reason) = &row.locked {
                        check = check.blocked(Some(reason.clone()));
                    } else {
                        check = check.on_click(cx.listener(move |root, _, _, cx| {
                            root.app
                                .campaign_content
                                .toggle_entry(module, entry, !checked);
                            cx.notify();
                        }));
                    }
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(S)
                        .h(px(30.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(check)
                        .child(
                            kit::Link::new(id("content-entry-name", entry), row.name.clone())
                                .on_click(cx.listener(move |root, _, _, cx| {
                                    root.app.campaign_content.open_in_lookup(entry);
                                    cx.notify();
                                })),
                        )
                        .child(kit::text(Type::Small, c.muted, row.subtitle.clone()))
                        .children(row.needed.clone().map(|needed| {
                            kit::text(
                                Type::Small,
                                c.document.read_only,
                                if row.subtitle.is_empty() {
                                    needed
                                } else {
                                    format!("· {needed}")
                                },
                            )
                        }))
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        }),
        cx,
    );
    div()
        .flex()
        .flex_col()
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
