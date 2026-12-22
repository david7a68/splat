//! The Library's reader pane (`Library::editor` and `editor_pane`): a form in its place, the empty
//! reader, or the open entry: its toolbar, its owner and file line, its save row, then Read (the
//! title, the body's notices, the body) or Edit Markdown (the editor), or a changed file's
//! choices and comparison; the pane's footer under it all.
use super::{footer, forms};
use crate::design::results::Kept as _;
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::reader::entry::{EntryText, EntryView, LibraryWidth, Source};
use crate::gui::theme::{Density, HAIRLINE_WIDTH, L, READER_MEASURE, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::library::model::{ReaderAct, ReaderView, ToolbarOwner};
use crate::library::view::NoLinks;
use crate::lookup::ContentIndex;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};
use std::rc::Rc;
use std::sync::Arc;

/// The measure for a read-only source or a lone draft after its file is deleted.
const SOURCE_MEASURE: gpui::Pixels = px(crate::library::EDITOR_MAX_WIDTH);

/// Two columns of prose and their scroll bar. Comparisons and wide tables
/// can use the full reader without changing the list or its splitter.
pub(super) fn measure() -> gpui::Pixels {
    LibraryWidth::pair()
}

pub(super) fn pane(
    root: &mut SplatRoot,
    index: &Option<Arc<ContentIndex>>,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = kit::messages::Footer::new("library-footer", window, cx);
    if let Some(body) = forms::active(root, window, cx) {
        // A form has no reader: the page's results sit in the pane's message footer.
        let lines = root
            .app
            .library
            .form_footer(&footer.frame, &root.app.campaigns);
        let scope = footer::reader_scope();
        let pane = kit::Pane::form("library-form", &scope)
            .child(body)
            .messages(footer::render(footer, &scope, lines, cx));
        return div()
            .size_full()
            .max_w(measure())
            .child(pane)
            .into_any_element();
    }
    let subtitle = root.app.library.open_subtitle();
    let view = {
        let app = &mut root.app;
        // The modal owns the available Undo for its copy until it closes.
        let dialog = app
            .copy_dialog
            .as_ref()
            .and_then(|dialog| dialog.completed())
            .and_then(|(_, path, _)| path);
        app.library.reader_view(
            &footer.frame,
            dialog,
            &app.campaigns,
            index.as_ref(),
            &subtitle,
        )
    };
    let Some((view, mut lines)) = view else {
        return div()
            .size_full()
            .max_w(measure())
            .child(empty_reader(root, footer, cx))
            .into_any_element();
    };
    if let Some(addition) = &root.pages.library.fight_addition {
        lines.extend(addition.line(root));
    }
    let footer = footer::render(footer, &footer::reader_scope(), lines, cx);
    entry(root, view, width, footer, index, window, cx)
}

/// No entry open: the empty reader, with the page's results in its footer.
fn empty_reader(
    root: &mut SplatRoot,
    footer: kit::messages::Footer,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let campaigns = &root.app.campaigns;
    let body = if root.app.library.list_is_empty() {
        "Change the search or filters to see entries."
    } else if campaigns.active_campaign().is_some() || !campaigns.modules().is_empty() {
        "Choose one from the list, or make a new one."
    } else {
        "Choose one from the list."
    };
    let lines = root
        .app
        .library
        .empty_reader_footer(&footer.frame, &root.app.campaigns);
    let scope = footer::reader_scope();
    kit::Pane::form("library-empty-reader", &scope)
        .child(kit::empty_state(
            icons::LIBRARY,
            "No entry open",
            body,
            None::<AnyElement>,
        ))
        .messages(footer::render(footer, &scope, lines, cx))
        .into_any_element()
}

fn more_id(owner: &ToolbarOwner) -> ElementId {
    SharedString::from(format!("library-more-{owner:?}")).into()
}

pub(crate) fn dismiss_more(root: &SplatRoot, window: &mut Window, cx: &mut gpui::App) {
    if root.app.page == crate::Page::Library
        && let Some(owner) = root.app.library.toolbar_owner()
        && kit::menu::is_open(&more_id(&owner), window, cx)
    {
        kit::menu::close_open_popup(window, cx);
    }
}

fn current(root: &SplatRoot, owner: &ToolbarOwner) -> bool {
    root.app.page == crate::Page::Library
        && root.app.library.toolbar_owner().as_ref() == Some(owner)
}

/// Keep a press with the campaign, fight and file that offered it. In particular, a
/// stale Add must never start another fight after the previous one closes.
#[derive(Clone, PartialEq, Eq)]
struct FightCommand {
    owner: ToolbarOwner,
    campaign: uuid::Uuid,
    intent: FightIntent,
    file: crate::lookup::EntryFile,
    displayed: crate::design::memo::Revision,
    indexed: crate::design::memo::Revision,
    name: String,
    blocked: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
enum FightIntent {
    Start(crate::world::StartFight),
    Add(uuid::Uuid, crate::world::AddToFight),
    Draft(uuid::Uuid, String),
}

fn fight_command(root: &SplatRoot, view: &ReaderView, draft: bool) -> Option<FightCommand> {
    let app = &root.app;
    let campaign = app.campaigns.active_id()?;
    let entry = view
        .entry()
        .filter(|entry| view.toolbar.usable_creature && entry.kind == "creature")?;
    let file = crate::lookup::EntryFile {
        folder: (&view.key.0).into(),
        path: view.key.1.clone(),
        id: entry.id,
        heading: None,
    };
    let index = app.lookup.index()?;
    let at = index.position(entry.id)?;
    // Two copies can have the same id. Only a campaign's actual choice can join.
    if index.entry_file(at).as_ref() != Some(&file) {
        return None;
    }
    let run = app.encounters.run();
    let intent = if draft {
        let (key, name) = app.encounters.library_destination()?;
        FightIntent::Draft(key, name)
    } else {
        let fight = crate::world::start_fight(&index.items[at], &index)?;
        match run {
            Some(run) => FightIntent::Add(run.id(), fight.addition(entry.id)?),
            None => FightIntent::Start(fight),
        }
    };
    let blocked = if app.library.unsaved_entry().is_some() || view.disk.is_some() {
        Some("Save or discard the creature’s changes first.".to_owned())
    } else if draft {
        None
    } else if let Some(run) = run {
        run.add_to_fight_reason(entry)
    } else {
        app.encounters.plan_blocked().map(str::to_owned)
    };
    Some(FightCommand {
        owner: app.library.toolbar_owner()?,
        campaign,
        intent,
        file,
        displayed: view.parsed.revision(),
        indexed: index.items[at].revision(),
        name: view.name.clone(),
        blocked,
    })
}

impl FightCommand {
    fn appearance(&self) -> (String, &'static str, String) {
        match &self.intent {
            FightIntent::Draft(_, name) => (
                format!("Add to {name}"),
                icons::ADD,
                format!("Add to {name}"),
            ),
            FightIntent::Start(_) => (
                "Start fight".into(),
                icons::RUN,
                format!("Start a fight with {}", self.name),
            ),
            FightIntent::Add(..) => (
                "Add to fight".into(),
                icons::ADD,
                format!("Add {} to the fight", self.name),
            ),
        }
    }

    fn button(&self, cx: &mut Context<SplatRoot>) -> kit::Button {
        let command = self.clone();
        let (label, icon, name) = self.appearance();
        let id = if matches!(self.intent, FightIntent::Draft(..)) {
            "library-add-draft"
        } else {
            "library-fight"
        };
        kit::Button::quiet(id, label)
            .icon(icon)
            .name(name)
            .density(Density::Read)
            .blocked(self.blocked.clone())
            .on_click(kit::clicked(cx, move |root| command.press(root)))
    }

    fn menu_item(self, cx: &mut Context<SplatRoot>) -> kit::MenuItem {
        let (label, icon, name) = self.appearance();
        kit::MenuItem::new(label)
            .icon(icon)
            .accessible_name(name)
            .blocked(self.blocked.clone())
            .on_click(kit::clicked(cx, move |root| self.press(root)))
    }

    fn press(&self, root: &mut SplatRoot) {
        if !current(root, &self.owner) || self.blocked.is_some() {
            return;
        }
        let Some(index) = root.app.lookup.index() else {
            return;
        };
        let app = &mut root.app;
        let Some((view, _)) = app.library.reader_view(
            &crate::design::outcome::PaneFrame::footer(false),
            None,
            &app.campaigns,
            Some(&index),
            &app.library.open_subtitle(),
        ) else {
            return;
        };
        if fight_command(root, &view, matches!(self.intent, FightIntent::Draft(..))).as_ref()
            != Some(self)
        {
            return;
        }
        let app = &mut root.app;
        match &self.intent {
            FightIntent::Draft(key, _) => {
                if !app.library.reader_matches_disk() {
                    app.library.report_error(
                        "The creature changed on disk. Reload the Library first.".to_owned(),
                    );
                    return;
                }
                super::add_to_draft(
                    root,
                    *key,
                    self.file.id,
                    self.name.clone(),
                    self.file.path.clone(),
                );
            }
            FightIntent::Start(fight) => app.start_fight_with(fight),
            FightIntent::Add(_, add) => {
                if let Some(reason) = app.add_from_reader(&index, add) {
                    app.library.report_error(reason);
                } else if let Some(step) = app
                    .encounters
                    .run()
                    .and_then(|run| run.newest_step_result())
                {
                    root.pages.library.fight_addition = Some(FightAddition {
                        owner: self.owner.clone(),
                        step: step.value().owner(),
                        name: view.name,
                    });
                }
            }
        }
    }
}

/// A reference to the run's own result. Both the result and its Undo need
/// the newest step, even when another action lands between paint and press.
pub(super) struct FightAddition {
    owner: ToolbarOwner,
    step: crate::encounter_run::StepOwner,
    name: String,
}

impl FightAddition {
    fn line(
        &self,
        root: &SplatRoot,
    ) -> Option<crate::library::model::FooterLine<crate::library::LibraryPress>> {
        use crate::design::outcome::{PaneFrame, Said, UndoStep, Verb};
        let shown = root
            .app
            .encounters
            .run()?
            .newest_step_result()
            .filter(|step| current(root, &self.owner) && step.value().owner() == self.step)?;
        let frame = PaneFrame::new();
        let line = shown.outcome(&frame, |_| {
            Said::new(crate::sentence!("Added “{}” to the fight.", self.name))
                .undo(
                    UndoStep::of(Verb::Add, self.name.clone())
                        .pressed_as(crate::library::LibraryPress::UndoFight),
                )
                .into()
        });
        Some(line.into_plain())
    }
}

pub(super) fn undo_fight(root: &mut SplatRoot, ticket: Option<crate::design::results::Ticket>) {
    if let Some(addition) = &root.pages.library.fight_addition
        && current(root, &addition.owner)
        && let Some(run) = root.app.encounters.run_mut()
    {
        if ticket.is_some()
            && run
                .newest_step_result()
                .is_some_and(|step| step.value().owner() == addition.step)
        {
            run.undo();
        }
    }
}

/// Reserve the measured width for the current entry’s reading and source modes.
fn toolbar_mode(
    view: &ReaderView,
    owner: ToolbarOwner,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (kit::Segmented, gpui::Pixels) {
    let bar = &view.toolbar;
    let mode = kit::Segmented::new(
        "library-mode",
        ["Read", bar.source_label],
        usize::from(bar.source),
    )
    .on_select(kit::on_edit(cx, move |root, at: &usize| {
        if current(root, &owner) {
            root.app.library.set_source(*at == 1);
        }
    }));
    let reserved = mode.width(window);
    (mode, reserved)
}

/// Keep the mode and as many leading actions as fit. Measure the actual
/// column, including any change to a splitter or the panel beside it.
fn toolbar(
    root: &mut SplatRoot,
    view: &ReaderView,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let bar = &view.toolbar;
    let width = window.use_keyed_state("library-toolbar-width", cx, |_, _| px(0.));
    let mut room = *width.read(cx);
    let owner = root.app.library.toolbar_owner().expect("an open note");
    let reserve = kit::IconButton::SIZE + S;
    let mut items = Vec::new();
    let pin = view.entry().and_then(|entry| {
        crate::gui::pages::screen::placement::pin_controls(root, entry.id, "library-pin", cx)
    });
    let fight = fight_command(root, view, false);
    let draft = if view.editable && root.app.encounters.builder_open() {
        fight_command(root, view, true)
    } else {
        None
    };
    let (mode, reserved) = toolbar_mode(view, owner.clone(), window, cx);
    let mut line = kit::h_flex()
        .relative()
        .w_full()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::on_prepaint(move |bounds, window, cx| {
            if *width.read(cx) != bounds.size.width {
                width.update(cx, |width, _| *width = bounds.size.width);
                crate::gui::kit::refresh_next_frame(window);
            }
        }));
    // With Lookup beside a narrow list even the mode may need the menu.
    let extras = !bar.actions.is_empty() || draft.is_some() || fight.is_some() || pin.is_some();
    if room < reserved || (extras && room < reserved + reserve) {
        mode.in_menu(window, cx);
        for (source, label) in [(false, "Read"), (true, bar.source_label)] {
            let owner = owner.clone();
            items.push(
                kit::MenuItem::new(label)
                    .checked(source == bar.source)
                    .blocked(bar.mode_blocked.clone())
                    .on_click(kit::clicked(cx, move |root| {
                        if current(root, &owner) {
                            root.app.library.set_source(source);
                        }
                    })),
            );
        }
        room = px(0.);
    } else {
        let mode = match &bar.mode_blocked {
            Some(reason) => div()
                .id("library-mode-lock")
                .opacity(0.6)
                .with_tooltip(reason.clone())
                .child(mode)
                .into_any_element(),
            None => mode.into_any_element(),
        };
        room -= reserved;
        line = line.child(div().w(reserved).child(mode));
    }
    for command in draft.into_iter().chain(fight) {
        let button = command.button(cx);
        let needed = button.width(window) + S;
        if needed + reserve <= room {
            room -= needed;
            line = line.child(button);
        } else {
            items.push(command.menu_item(cx));
        }
    }
    if let Some((button, item)) = pin {
        let needed = S + crate::gui::pages::screen::placement::pin_width(window);
        if needed + reserve <= room {
            room -= needed;
            line = line.child(button);
        } else {
            items.push(item);
        }
    }
    let mut used = px(0.);
    let buttons = bar
        .actions
        .iter()
        .enumerate()
        .map(|(at, (label, _, _))| {
            let button =
                kit::Button::quiet(ElementId::Name(format!("library-act-{at}").into()), *label)
                    .density(Density::Read);
            used += S + button.width(window);
            (button, used)
        })
        .collect::<Vec<_>>();
    // Reserve More even on a wide reader. Delete is always last, apart from frequent actions.
    if !items.is_empty()
        || used > room
        || bar
            .actions
            .iter()
            .any(|(_, act, _)| *act == ReaderAct::Delete)
    {
        room -= reserve;
    }
    for ((button, end), &(label, act, ref blocked)) in buttons.into_iter().zip(&bar.actions) {
        let owner = owner.clone();
        let press = kit::clicked(cx, move |root| {
            if root.app.page == crate::Page::Library {
                let index = super::link_index(root);
                let app = &mut root.app;
                app.library
                    .reader_act(&owner, label, act, &app.campaigns, index.as_ref());
            }
        });
        if act != ReaderAct::Delete && end <= room {
            line = line.child(button.blocked(blocked.clone()).on_click(press));
        } else {
            let item = kit::MenuItem::new(label)
                .blocked(blocked.clone())
                .on_click(press);
            items.push(if act == ReaderAct::Delete {
                item.removal()
            } else {
                item
            });
        }
    }
    if !items.is_empty() {
        let menu = items.into_iter().fold(
            kit::MenuButton::more(more_id(&owner), "library-more", "this entry"),
            kit::MenuButton::item,
        );
        line = line.child(div().flex_1().min_w_0().flex().justify_end().child(menu));
    }
    line.into_any_element()
}

/// The owner and file line: the owner's status, then the path and its links.
fn file_line(view: &ReaderView, width: f32, window: &Window) -> AnyElement {
    let c = colors();
    let line = &view.file_line;
    let (icon, words, color) = &line.status;
    let link = |text| kit::text::width(window, Type::Body, text) + S;
    let status = kit::text::width(window, Type::Small, words) + Density::Read.control();
    let links = if line.folder_only {
        link("Show folder")
    } else {
        link("Show file")
    };
    let extra = if line.obsidian {
        link("Edit in Obsidian")
    } else {
        px(0.)
    };
    let compact = f32::from(status + links + extra + L) > width;
    let mut row = kit::h_flex()
        .when(compact, |row| row.flex_wrap())
        .gap(S)
        .min_w_0()
        .min_h(Density::Read.control())
        .child(
            kit::status(&kit::Status::new(
                *icon,
                words.clone(),
                theme::color(*color),
            ))
            .flex_none()
            .max_w_full(),
        );
    if let Some((folder, relative)) = &line.file {
        let path = folder.join(relative);
        if line.folder_only {
            let folder = path
                .ancestors()
                .skip(1)
                .find(|folder| folder.is_dir())
                .unwrap_or(folder)
                .to_path_buf();
            if !relative.is_empty() && !line.status.1.contains("deleted") {
                row = row.child(kit::secondary_text(relative.clone()));
            }
            if let Some(url) = crate::design::outcome::file_url(&folder) {
                row = row.child(
                    kit::link("library-show-folder", "Show folder")
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        } else {
            row = row.child(
                div()
                    .id("library-path")
                    .min_w_0()
                    .flex_shrink_1()
                    .with_tooltip(path.display().to_string())
                    .child(kit::text::path_line(Type::Small, c.muted, relative.clone())),
            );
            if let Some(from) = &line.moved_from {
                row = row.child(kit::secondary_text(from.clone()));
            }
            if line.obsidian {
                row = row.child(kit::OpenFile::Edit(path.clone()).link("library-obsidian"));
            }
            row = row.child(kit::OpenFile::Show(path).link("library-show-file"));
        }
    }
    row.into_any_element()
}

/// The save row: the draft's word, Discard and the reason at the left, Save at the right.
fn save_row(
    view: &mut ReaderView,
    owns_key: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let row = view.save_row.as_ref()?;
    let repairing = row.problem.is_some();
    let result = view.discarded.take().map(|line| {
        let undo = line.undo.as_ref().expect("Discard has Undo");
        let button = kit::Button::quiet("library-undo-discard", "Undo")
            .name(undo.label.clone())
            .density(Density::Read);
        let result_words = line.words.clone();
        let words = if repairing {
            "Discarded".into()
        } else {
            line.words.clone()
        };
        let undo = kit::Undo::new(
            &footer::reader_scope(),
            line.ticket_order(),
            button,
            kit::on_window_act(cx, move |root, _, cx| {
                if let Some(press) = line.press_undo() {
                    footer::press_line(root, press);
                    cx.notify();
                }
            }),
        );
        kit::h_flex()
            .gap(S)
            .min_w_0()
            .child(
                div()
                    .id("library-discard-result")
                    .min_w_0()
                    .with_tooltip(result_words)
                    .child(kit::secondary_text(words).truncate()),
            )
            .child(if repairing { undo.fixed_width() } else { undo })
    });
    let save = kit::Button::primary_when(row.primary, "library-save", "Save entry")
        .density(Density::Read)
        .blocked(row.save_blocked.clone())
        .on_click(kit::clicked(cx, |root| {
            let app = &mut root.app;
            app.library.save(&app.campaigns);
        }));
    // Leave the room for the correction while Save is blocked by a parse error.
    let save = if repairing {
        save
    } else {
        save.key_when("Ctrl+S", owns_key)
    };
    Some(
        kit::manual_save_row("library-draft-scope", result.is_none().then_some(row.word))
            .gap(S)
            .when(!view.toolbar.source, |row| row.max_w(SOURCE_MEASURE))
            .children(result)
            .when(row.discard, |line| {
                line.child(
                    kit::Button::quiet("library-discard", "Discard").on_click(kit::clicked(
                        cx,
                        |root| {
                            root.app.library.discard();
                        },
                    )),
                )
            })
            .children(row.problem.as_ref().map(|reason| {
                kit::target(
                    div()
                        .id("library-parse-error")
                        .min_w_0()
                        .flex_1()
                        .with_tooltip(reason.clone())
                        .child(
                            kit::text(
                                Type::Small,
                                theme::color(row.word.status().color),
                                reason.clone(),
                            )
                            .truncate(),
                        ),
                    "Library correction",
                )
            }))
            .when(!repairing, |line| line.child(div().flex_1()))
            .child(save)
            .into_any_element(),
    )
}

/// A notice in the body with its repair.
fn notice(
    at: usize,
    notice: &crate::library::model::BodyNotice,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut message = kit::Message::new(notice.tone, notice.words.clone());
    let mut help = None;
    if let Some((words, blocked, words_help)) = &notice.repair {
        let again = words == "Try again";
        message = message.action(
            kit::Button::secondary(
                ElementId::Name(format!("library-repair-{at}").into()),
                words.clone(),
            )
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(kit::clicked(cx, move |root| {
                if again {
                    let ctx = root.ctx.clone();
                    root.app.library.read_again(&ctx, &root.app.campaigns);
                } else {
                    root.app.library.repair();
                }
            })),
        );
        help = words_help.clone();
    }
    kit::v_flex()
        .gap(XS)
        .pb(L)
        .child(message)
        .children(help.map(kit::help))
        .children(notice.details.clone().map(technical_details))
        .into_any_element()
}

/// The system's own words under `Technical details`.
fn technical_details(words: String) -> impl IntoElement {
    let c = colors();
    kit::v_flex()
        .gap(XS)
        .child(kit::secondary_text("Technical details"))
        .child(kit::text(Type::Small, c.faint, words))
}

/// The open entry.
fn entry(
    root: &mut SplatRoot,
    mut view: ReaderView,
    width: f32,
    footer: Vec<AnyElement>,
    index: &Option<Arc<ContentIndex>>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages
        .library
        .show_file(root.app.campaigns.active_id(), &view.key);
    if let Some(found) = root.app.library.take_lookup_match(&view.key) {
        root.pages.library.find.restore_match(found, window, cx);
    }
    let mut head = kit::v_flex()
        .w_full()
        .flex_none()
        .child(if root.pages.library.find.is_open() {
            let owner = root.app.library.toolbar_owner().expect("an open note");
            toolbar_mode(&view, owner, window, cx).0.in_menu(window, cx);
            kit::FindBar::new("library-find", &root.pages.library.find)
                .in_header()
                .placeholder("Find in entry")
                .into_any_element()
        } else {
            div()
                .min_h(theme::CONTROL_HEIGHT)
                .child(toolbar(root, &view, window, cx))
                .into_any_element()
        })
        .child(file_line(&view, width, window));
    if view.entry().is_some_and(|entry| entry.kind == "package")
        && view
            .toolbar
            .actions
            .iter()
            .any(|(_, act, _)| *act == ReaderAct::Choose)
    {
        head = head.child(kit::help("Using the whole package saves this campaign’s choices now and includes future additions."));
    }
    if let Some(row) = save_row(&mut view, root.pages.save.on_page(), cx) {
        head = head.child(row);
    } else if view.toolbar.source && view.origin.builtin {
        head = head.child(kit::secondary_text(
            "Built-in entries are read only. Copy to… makes one you can edit.",
        ));
    }
    if view.editable && view.parsed.empty_actions && view.disk.is_none() {
        head = head.child(kit::help(if view.toolbar.source {
            "No actions yet. Add attacks under Actions."
        } else {
            "No actions yet. Choose Edit Markdown and add attacks under Actions."
        }));
    }
    if let Some(discarded) = view.discarded.take() {
        head = head.children(footer::render_named(
            "library-discarded",
            &footer::reader_scope(),
            vec![discarded],
            cx,
        ));
    }
    let (body, span) = if let Some(disk) = &view.disk {
        (disk_body(&view, disk, cx), LibraryWidth::Full)
    } else if view.toolbar.source {
        // One editor state per file, kept by the page, so a repair or a new creature can put
        // the caret where `editor_pane` puts it.
        let key = format!("{:?}-{}", view.key.0, view.key.1);
        let (handle, returning) = match &root.pages.library.editor {
            Some((kept, handle)) if *kept == key => (handle.clone(), true),
            _ => {
                let handle = kit::EditorHandle::new("", window, cx);
                root.pages.library.editor = Some((key.clone(), handle.clone()));
                (handle, false)
            }
        };
        if let Some(focus) = root
            .app
            .library
            .take_editor_focus(view.repair_line, returning)
        {
            use crate::library::model::EditorFocus;
            handle.show_words(view.draft.clone(), window, cx);
            handle.focus(window, cx);
            match focus {
                EditorFocus::Keep => {}
                EditorFocus::Caret(at) => handle.set_caret(at, cx),
            }
        }
        let editable = view.editable;
        let id = ElementId::Name(format!("library-editor-{key}").into());
        root.pages.library.find.search_editor(
            &id,
            &view.draft,
            view.parsed.revision(),
            &handle,
            window,
            cx,
        );
        let editor = kit::TextEditor::new(id, view.draft.clone())
            .handle(&handle)
            .name("Markdown editor")
            .mono()
            .fill()
            // A built-in entry's source reads and copies, but takes no typing.
            .read_only(!editable)
            .follow_links(view.entry().map(crate::lookup::NoteFile::of))
            .on_note_link(follow_note(index, cx))
            .on_change(cx.listener(move |root, words: &str, _, cx| {
                if editable {
                    root.app.library.edit_draft(words);
                    cx.notify();
                }
            }));
        let source = div().size_full().pt(XS).child(editor);
        if editable {
            (source.into_any_element(), LibraryWidth::Full)
        } else {
            (
                source.max_w(SOURCE_MEASURE).into_any_element(),
                LibraryWidth::Pair,
            )
        }
    } else {
        read_body(root, &view, index, px(width), window, cx)
    };
    let editing = view.toolbar.source && view.disk.is_none();
    let comparing = view
        .disk
        .as_ref()
        .is_some_and(|disk| disk.disk_text().is_some());
    let choices = view.link_choices.as_ref().map(|choices| {
        let mut line = kit::flex_row().flex_wrap().gap(S);
        for (at, words, target) in &choices.rows {
            let shown = choices.clone();
            let at = *at;
            let to = index
                .as_ref()
                .filter(|_| {
                    root.app
                        .library
                        .links()
                        .is_some_and(|links| links.has_card(at))
                })
                .map(|index| index.entry_link(target.id(), &target.file().1));
            line = line.child(
                kit::Link::object(
                    ElementId::Name(format!("library-link-choice-{at}").into()),
                    words.clone(),
                    to,
                )
                .on_click(kit::clicked(cx, move |root| {
                    if let Some((id, heading)) = root.app.library.choose_link(&shown, at) {
                        land_link(root, id, heading);
                    }
                })),
            );
        }
        line
    });
    let mut pane = kit::Pane::form(
        ElementId::Name(format!("library-reader-{:?}-{}", view.key.0, view.key.1).into()),
        &footer::reader_scope(),
    )
    .header(head)
    .children(choices)
    // The footer can restore a removed entry. Pressing Undo must not first pick
    // the automatic preview and expire that entry's draft.
    .child(
        div()
            .w_full()
            .when(editing || comparing, |view| view.h_full())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|root, _, _, _| root.app.library.use_reader()),
            )
            .child(body),
    );
    if let Some(duplicate) = view.duplicate.take() {
        pane = pane.review(
            kit::QuietSection::new(
                ElementId::Name(format!("library-duplicate-{:?}", view.key).into()),
                "Repair duplicate entry",
            )
            .default_open(true)
            .children(footer::render_named(
                "library-duplicate",
                &footer::reader_scope(),
                vec![duplicate],
                cx,
            )),
        );
    }
    pane = if editing || comparing {
        pane.fixed()
    } else {
        pane.scroll(&root.pages.library.reader_scroll)
    };
    pane = pane
        .find_in_header(&root.pages.library.find)
        .messages(footer);
    // The mode row heads the whole entry: Ctrl+Tab from the editor or the prose steps it.
    // Keep the scroll bar next to the last column, unless a wide table needs the room.
    let reader = kit::layer::scroll_room(pane.note_column(), px(0.));
    kit::tabs::scope(reader, "library-mode")
        .when_some(span.limit(), |reader, limit| reader.max_w(limit))
        .on_scroll(cx.listener(|root, _, _, _| root.app.library.use_reader()))
        .min_h_0()
        .into_any_element()
}

/// Read: the title with the entry's picture, the body's notices, then the entry as the reader
/// shows it: a stat block, a spell's
/// or an item's facts, class features, related entries and the closed end sections. Its related,
/// feature and spell links open their entries here; a note link in its words opens its entry, or
/// offers its choices.
fn read_body(
    root: &mut SplatRoot,
    view: &ReaderView,
    index: &Option<Arc<ContentIndex>>,
    room: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, LibraryWidth) {
    let mut head = kit::v_flex().w_full().max_w(READER_MEASURE).pt(XS).child(
        crate::gui::pages::reader::entry::title_with_art(
            &view.title,
            &view.subtitle,
            view.entry(),
            cx,
        ),
    );
    if !view.notices.is_empty() {
        head = head.child(kit::gap(L));
    }
    for (at, item) in view.notices.iter().enumerate() {
        head = head.child(notice(at, item, cx));
    }
    let open = kit::on_edit(
        cx,
        |root, link: &crate::gui::pages::reader::entry::EntryLink| {
            root.app
                .library
                .open_link_to(link.id, &link.path, link.owner.as_deref());
        },
    );
    let follow = follow_note(index, cx);
    // The text is kept by the draft's parse, one for each revision of the draft's words.
    let parsed = view.parsed.clone();
    let name = view.name.clone();
    let source = Source {
        path: view.origin.path.clone(),
        owner: view.origin.owner.clone(),
        folder: Some(crate::lookup::Folder::from(&view.key.0)),
    };
    let owner = ElementId::Name(format!("library-body-{}", view.note).into());
    let reader = EntryView::new(
        owner.clone(),
        (parsed.revision(), parsed.revision()),
        move || {
            let entry = parsed.as_ref().as_ref().ok();
            let body = entry.map_or("", |entry| entry.body.as_ref());
            // The draft's parse read the reading once; the title above reads the same.
            EntryText::read(&name, entry, parsed.reading.clone(), body, source)
        },
        Rc::new(NoLinks),
    )
    .library()
    // The Library draws no value block above the entry.
    .empty_value_block(false)
    .on_open(move |link, window, cx| open(link, window, cx))
    .on_own_note(follow)
    .destinations(library_destination(index, cx))
    .jump_in(&root.pages.library.reader_scroll)
    .lands(root.pages.library.asked.landing())
    .find(&root.pages.library.find);
    let reader = if view.editable {
        let owner = root.app.library.toolbar_owner();
        reader.on_fix_line(kit::on_edit(cx, move |root, line: &usize| {
            if root.app.library.toolbar_owner() == owner {
                root.app.library.edit_line(*line);
            }
        }))
    } else {
        reader
    };
    let (reader, span) = match root.app.library.links() {
        Some(links) => reader.render_with(links, room, window, cx),
        None => reader.render_with(&NoLinks, room, window, cx),
    };
    let body = kit::v_flex()
        .w_full()
        .relative()
        .child(kit::markdown::select::entry(
            owner,
            view.entry().map(crate::lookup::NoteFile::of),
        ))
        .child(head)
        .child(reader)
        .child(kit::markdown::select::end())
        .into_any_element();
    (body, span)
}

/// A note link pressed in the entry (its reader, or Ctrl+click in its source): the Library opens
/// the note it names, at its heading.
/// Where a link in the Library's reader goes, for its card: a note link by the Library's own
/// rule (`LibraryModel::note_destination`, which its press follows), a bold name by the link
/// index's, as Lookup opens it.
fn library_destination(
    index: &Option<Arc<ContentIndex>>,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(
    &crate::markdown_view::LinkTarget,
    Option<&crate::lookup::NoteFile>,
    &gpui::App,
) -> Option<crate::lookup::card::Destination>
+ 'static {
    let (index, root) = (index.clone(), cx.entity().downgrade());
    move |target, _, cx| {
        let index = index.as_ref()?;
        match target {
            crate::markdown_view::LinkTarget::Note(note) => {
                // The reader draws after the root's render: the root is free to read.
                let root = root.upgrade()?;
                Some(root.read(cx).app.library.note_destination(note, index))
            }
            crate::markdown_view::LinkTarget::Lookup(words) => Some(index.bold_name(words)),
            _ => None,
        }
    }
}

fn follow_note(
    index: &Option<Arc<ContentIndex>>,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&str, &mut Window, &mut gpui::App) + 'static {
    let link_index = index.clone();
    cx.listener(move |root, note: &str, _, cx| {
        use crate::lookup::card::Destination;
        let Some(index) = link_index.as_deref() else {
            return;
        };
        root.app.library.dismiss_links();
        let to = root.app.library.note_destination(note, index);
        // A link to the file on screen (a heading of this note) jumps in it: the link resolver
        // finds it in the file the link is in, not in a sync copy with its id.
        if let Destination::Object { id, heading, .. } = &to
            && root.app.library.in_open_file(&to)
            && let Some(reading) = root.app.library.reading()
        {
            let column = root.pages.library.reader_scroll.clone();
            root.pages
                .library
                .asked
                .ask(reading, *id, heading.clone(), &column);
            cx.notify();
            return;
        }
        match to {
            Destination::Object { id, path, heading } => {
                if root.app.library.open_link_to(id, &path, None) {
                    land_link(root, id, heading);
                }
            }
            Destination::Several { .. } => root.app.library.offer_links(note, index),
            Destination::Timeline(ref id) => {
                if root.app.timeline.position(id).is_some() {
                    root.app.lookup.open_destination(&to);
                } else {
                    root.app.library.missing_event();
                }
            }
            Destination::Nothing { .. } | Destination::Pending(_) => {}
        }
        cx.notify();
    })
}

/// The reader that opened the file owns the jump, including Lookup beside an edit.
fn land_link(root: &mut SplatRoot, id: uuid::Uuid, heading: Option<String>) {
    if root.app.library.peek_id() == Some(id) {
        // Lookup beside a draft shows the entry: Lookup's reader takes the jump.
        let column = root.pages.lookup.jump.scroll(id);
        root.pages.lookup.jump.asked.ask(id, id, heading, &column);
    } else if let Some(reading) = root.app.library.reading()
        && reading.id() == id
    {
        // A heading belongs to the destination's column, even before its first frame.
        root.pages
            .library
            .show_file(root.app.campaigns.active_id(), reading.file());
        let column = root.pages.library.reader_scroll.clone();
        root.pages.library.asked.ask(reading, id, heading, &column);
    }
}

/// A changed file: its warning with the two choices, then the comparison (or the draft alone
/// when the file has gone, or the system's words when it cannot be read).
fn disk_body(
    view: &ReaderView,
    disk: &crate::library::model::DiskView,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let shown = disk.clone();
    let choose = cx.listener(move |root, choice: &crate::design::DraftChoice, _, cx| {
        let app = &mut root.app;
        app.library
            .choose_disk(&shown, *choice, &root.ctx, &app.campaigns);
        cx.notify();
    });
    let message = kit::Message::new(disk.tone, disk.words.clone())
        .copy_draft("library-copy-draft", view.draft.clone());
    let message = message.draft_choices(
        ("library-disk-keep", disk.keep()),
        ("library-disk-lose", disk.lose()),
        if disk.disk_text().is_some() {
            kit::outcome::DraftRisk::Write
        } else if disk.details().is_some() {
            kit::outcome::DraftRisk::Undo
        } else {
            kit::outcome::DraftRisk::Missing
        },
        choose,
    );
    let mut body = kit::v_flex().w_full().gap(S).child(message);
    if let Some(details) = disk.details() {
        body = body.child(technical_details(details.clone()));
        return body.into_any_element();
    }
    match disk.disk_text() {
        Some(text) => body
            .size_full()
            .child(kit::target(
                div().flex_1().min_h_0().child(
                    kit::DraftComparison::new(
                        ElementId::Name(
                            format!("library-comparison-{:?}-{}", view.key.0, view.key.1).into(),
                        ),
                        view.draft.clone(),
                        text.clone(),
                    )
                    .source(),
                ),
                "Library file comparison",
            ))
            .into_any_element(),
        None => body
            .child(kit::group_heading("Your draft", 0, false))
            .child(
                div()
                    .max_w(SOURCE_MEASURE)
                    .p(S)
                    .bg(c.well)
                    .border(HAIRLINE_WIDTH)
                    .border_color(c.field_border)
                    .ty(Type::Mono)
                    .text_color(c.text)
                    .child(SharedString::from(view.draft.clone())),
            )
            .into_any_element(),
    }
}
