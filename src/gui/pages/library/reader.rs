//! The open entry: its tools, its file, the reader or the editor, and what needs the DM's choice.
use super::{AddedTo, forms, newest_step, results};
use crate::content_workspace::{UNREAD_FILE, manifest_fault_tone};
use crate::design::outcome::file_url;
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::{
    reader::entry::{EntryLink, EntryText, EntryView, LibraryWidth, Source, title_with_art},
    screen::placement,
};
use crate::gui::theme::{self, Density, HAIRLINE_WIDTH, L, READER_MEASURE, S, Type, TypeExt, XS};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{
    self, DiskChange, FileId, Focus, Library, Note, OPEN_NEEDS_ONE_FILE, OpenElsewhere, Owner,
    Scope, view::NoLinks,
};
use crate::lookup::{ContentIndex, NoteFile, card::Destination};
use crate::markdown_view::LinkTarget;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use std::{path::Path, rc::Rc, sync::Arc};
use uuid::Uuid;

const SOURCE_MEASURE: Pixels = px(library::EDITOR_MAX_WIDTH);
/// The room of the menu button at the end of the tools.
const MORE: Pixels = px(24. + 8.);
const READ_ONLY: &str = "Built-in entries are read only. Copy to… makes one you can edit.";
const WHOLE_PACKAGE: &str =
    "Using the whole package saves this campaign’s choices now and includes future additions.";
const MAKE_NEEDS_COPY: &str =
    "Copy it to this campaign first. An NPC note links to a creature the campaign owns.";
const MAKE_NEEDS_CAMPAIGN: &str = "Open a campaign first. An NPC note belongs to a campaign.";

type Index<'a> = Option<&'a Arc<ContentIndex>>;

pub(super) fn measure() -> Pixels {
    LibraryWidth::pair()
}

fn named(words: impl Into<SharedString>) -> ElementId {
    ElementId::Name(words.into())
}

pub(super) fn pane(
    root: &mut SplatRoot,
    index: Index,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let scope = kit::UndoScope::new("library-reader");
    let (id, body) = if let Some(form) = forms::active(root, window, cx) {
        ("library-form", form)
    } else if let Some(file) = root.app.library.open_note().map(Note::file) {
        return entry(root, file, index, width, window, cx);
    } else {
        let library = &root.app.library;
        let campaigns = &root.app.campaigns;
        let words = if library.found().is_some_and(|found| found.is_empty()) {
            "Change the search or filters to see entries."
        } else if campaigns.active_id().is_some() || !campaigns.modules().is_empty() {
            "Choose one from the list, or make a new one."
        } else {
            "Choose one from the list."
        };
        let empty = kit::empty_state(icons::LIBRARY, "No entry open", words, None::<AnyElement>);
        ("library-empty-reader", empty.into_any_element())
    };
    let pane = kit::Pane::form(id, &scope)
        .child(body)
        .messages(results(root, cx));
    div()
        .size_full()
        .max_w(measure())
        .child(pane)
        .into_any_element()
}

fn more_id(library: &Library) -> Option<ElementId> {
    let file = library.open_note()?.file();
    Some(named(format!("library-more-{file:?}")))
}

pub(crate) fn dismiss_more(root: &SplatRoot, window: &mut Window, cx: &mut gpui::App) {
    if root.app.page == crate::Page::Library
        && let Some(id) = more_id(&root.app.library)
        && kit::menu::is_open(&id, window, cx)
    {
        kit::menu::close_open_popup(window, cx);
    }
}

// The entry in a fight.

enum Fight {
    Start(crate::world::StartFight),
    Add(crate::world::AddToFight),
    Draft(Uuid),
}

/// What the open creature can join, the words of the button, and why it waits.
fn fight(root: &SplatRoot, draft: bool) -> Option<(Fight, String, Option<String>)> {
    let app = &root.app;
    let library = &app.library;
    app.campaigns.active_id()?;
    let (at, loaded) = (library.selected()?, library.loaded.as_ref()?);
    let parsed = library.parsed()?;
    let entry = parsed.entry.as_ref().ok()?;
    if entry.kind != "creature"
        || !loaded.in_scope(at, Scope::Uses)
        || !loaded.duplicates(at).is_empty()
    {
        return None;
    }
    let index = app.lookup.index()?;
    let place = index.position(entry.id)?;
    if index.entry_file(place) != library.note_file(at) {
        return None;
    }
    let unsaved = (library.dirty() || library.disk.is_some())
        .then(|| "Save or discard the creature’s changes first.".to_owned());
    if draft {
        let builder = library.editable() && app.encounters.builder_open();
        let (key, name) = app.encounters.library_destination().filter(|_| builder)?;
        return Some((Fight::Draft(key), format!("Add to {name}"), unsaved));
    }
    let fight = crate::world::start_fight(&index.items[place], &index)?;
    Some(match app.encounters.run() {
        Some(run) => (
            Fight::Add(fight.addition(entry.id)?),
            "Add to fight".into(),
            unsaved.or_else(|| run.add_to_fight_reason(entry)),
        ),
        None => (
            Fight::Start(fight),
            "Start fight".into(),
            unsaved.or_else(|| app.encounters.plan_blocked().map(str::to_owned)),
        ),
    })
}

fn press_fight(root: &mut SplatRoot, draft: bool, id: Uuid) {
    let library = &root.app.library;
    let note = library.open_note().and_then(|note| note.entry.as_ref());
    let Some(entry) = note.filter(|entry| entry.id == id) else {
        return;
    };
    let (name, path) = (entry.name.clone(), entry.path.clone());
    let Some((fight, _, None)) = fight(root, draft) else {
        return;
    };
    match fight {
        Fight::Draft(key) => {
            super::add_to_draft(root, key, id, &name, &path);
        }
        Fight::Start(fight) => root.app.start_fight_with(&fight),
        Fight::Add(add) => {
            let Some(index) = root.app.lookup.index() else {
                return;
            };
            if let Some(why) = root.app.add_from_reader(&index, &add) {
                return root.app.library.report_error(why);
            }
            let Some(step) = newest_step(root) else {
                return;
            };
            let state = &mut root.pages.library;
            state.added.clear();
            state.added_to = Some(AddedTo::Fight(step.clone()));
            let words = format!("Added “{name}” to the fight.");
            let label = format!("Undo add {name}");
            state.added.done("", words, label, move |root| {
                let same = newest_step(root).as_ref() == Some(&step);
                let run = root.app.encounters.run_mut().filter(|_| same);
                run.ok_or("The fight went on. Undo this in the fight.")?
                    .undo();
                Ok(())
            });
        }
    }
}

// The tools over the entry.

struct Tool {
    button: AnyElement,
    width: Pixels,
    item: kit::MenuItem,
}

impl Tool {
    fn new(
        button: kit::Button,
        item: kit::MenuItem,
        blocked: Option<String>,
        press: impl Fn(&mut SplatRoot) + Clone + 'static,
        window: &Window,
        cx: &mut Context<SplatRoot>,
    ) -> Self {
        let button = button.density(Density::Read);
        let width = button.width(window) + S;
        let button = button.blocked(blocked.clone());
        Self {
            button: button
                .on_click(kit::clicked(cx, press.clone()))
                .into_any_element(),
            width,
            item: item.blocked(blocked).on_click(kit::clicked(cx, press)),
        }
    }
}

fn open_elsewhere(root: &mut SplatRoot, to: fn(Uuid) -> OpenElsewhere) {
    let library = &mut root.app.library;
    let entry = library.open_note().and_then(|note| note.entry.as_ref());
    library.open_elsewhere = entry.map(|entry| to(entry.id));
}

type Act = (&'static str, fn(&mut SplatRoot), Option<&'static str>);

const DELETE: &str = "Delete entry";

/// The acts on the open entry, and why one waits.
fn acts(root: &SplatRoot) -> Vec<Act> {
    let (library, campaigns) = (&root.app.library, &root.app.campaigns);
    let (Some(at), Some(loaded)) = (library.selected(), &library.loaded) else {
        return Vec::new();
    };
    let note = &loaded.notes[at];
    let held = library.page_locked();
    let one_file = (!loaded.duplicates(at).is_empty()).then_some(OPEN_NEEDS_ONE_FILE);
    let mut acts: Vec<Act> = Vec::new();
    let Some(entry) = &note.entry else {
        return acts;
    };
    let kind = entry.kind.as_str();
    let campaign = matches!(note.owner, Owner::Campaign(_));
    if campaign && kind == "world" {
        acts.push((
            "Open in World",
            |root| open_elsewhere(root, OpenElsewhere::World),
            one_file.or(held),
        ));
    } else if campaign && kind == "encounter" {
        acts.push((
            "Open in Encounters",
            |root| open_elsewhere(root, OpenElsewhere::Encounter),
            one_file.or(held),
        ));
    }
    if !["package", "campaign", "reference"].contains(&kind) {
        let nowhere = campaigns.modules().is_empty() && campaigns.all().is_empty();
        let nowhere = nowhere.then_some("Add a campaign or a package to copy entries into.");
        let copy: fn(&mut SplatRoot) = |root| root.app.library.copy_open();
        acts.push(("Copy to…", copy, nowhere.or(held)));
    }
    if kind == "creature" {
        let waits = match campaigns.active_id() {
            _ if campaign => None,
            None => Some(MAKE_NEEDS_CAMPAIGN),
            Some(_) => Some(MAKE_NEEDS_COPY),
        };
        let make: fn(&mut SplatRoot) = |root| root.app.library.make_npc_note();
        acts.push(("Make NPC note", make, waits.or(held)));
    }
    if let Some(label) = library.choose_label(campaigns) {
        let choose: fn(&mut SplatRoot) = |root| root.app.library.choose_open(&root.app.campaigns);
        acts.push((label, choose, held));
    }
    if kind == "creature" {
        let peek: fn(&mut SplatRoot) = |root| root.app.library.peek_open();
        acts.push(("Open in Lookup", peek, one_file));
        if campaigns.active_id().is_none() {
            acts.sort_by_key(|(.., waits)| waits.is_some());
        }
    }
    if campaign {
        acts.push((DELETE, |root| root.app.library.delete_entry(), held));
    }
    acts
}

fn modes(library: &Library, cx: &mut Context<SplatRoot>) -> (kit::Segmented, [&'static str; 2]) {
    let source = match library.editable() {
        true => "Edit Markdown",
        false => "Source",
    };
    let labels = ["Read", source];
    let mode = kit::Segmented::new("library-mode", labels, usize::from(library.source)).on_select(
        kit::on_edit(cx, |root, at: &usize| {
            root.app.library.set_source(*at == 1);
        }),
    );
    (mode, labels)
}

/// The tools on one line: what does not fit goes into the menu at its end.
fn toolbar(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let library = &root.app.library;
    let unread = library.open_note().is_some_and(|note| note.fault.is_some());
    let locked = unread.then_some(UNREAD_FILE);
    let entry = library.open_note().and_then(|note| note.entry.as_ref());
    let id = entry.map(|entry| entry.id);
    let mut tools = Vec::new();
    for draft in [true, false] {
        let Some(((fight, label, blocked), id)) = fight(root, draft).zip(id) else {
            continue;
        };
        let entry = library.open_name().unwrap_or_default();
        let (element, icon, name) = match fight {
            Fight::Draft(_) => ("library-add-draft", icons::ADD, label.clone()),
            Fight::Start(_) => (
                "library-fight",
                icons::RUN,
                format!("Start a fight with {entry}"),
            ),
            Fight::Add(_) => (
                "library-fight",
                icons::ADD,
                format!("Add {entry} to the fight"),
            ),
        };
        let button = kit::Button::quiet(element, label.clone()).icon(icon);
        let item = kit::MenuItem::new(label).icon(icon);
        let press = move |root: &mut SplatRoot| press_fight(root, draft, id);
        tools.push(Tool::new(
            button.name(name.clone()),
            item.accessible_name(name),
            blocked,
            press,
            window,
            cx,
        ));
    }
    let pin = id.and_then(|id| placement::pin_controls(root, id, "library-pin", cx));
    tools.extend(pin.map(|(button, item)| Tool {
        button,
        width: placement::pin_width(window) + S,
        item,
    }));
    let mut last = Vec::new();
    for (at, (label, act, blocked)) in acts(root).into_iter().enumerate() {
        let button = kit::Button::quiet(named(format!("library-act-{at}")), label);
        let item = kit::MenuItem::new(label);
        let blocked = blocked.map(str::to_owned);
        if label == DELETE {
            let press = kit::clicked(cx, act);
            last.push(item.removal().blocked(blocked).on_click(press));
        } else {
            tools.push(Tool::new(button, item, blocked, act, window, cx));
        }
    }
    let (mode, labels) = modes(&root.app.library, cx);
    let source = root.app.library.source;
    let reserved = mode.width(window);
    let width = window.use_keyed_state("library-toolbar-width", cx, |_, _| px(0.));
    let mut room = *width.read(cx) - reserved;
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
    let all: Pixels = tools.iter().map(|tool| tool.width).sum();
    if all > room || !last.is_empty() {
        room -= MORE;
    }
    let mut items = Vec::new();
    if room < px(0.) {
        mode.in_menu(window, cx);
        for (at, label) in labels.into_iter().enumerate() {
            let press = kit::clicked(cx, move |root| root.app.library.set_source(at == 1));
            let item = kit::MenuItem::new(label).checked(source == (at == 1));
            items.push(item.blocked(locked.map(str::to_owned)).on_click(press));
        }
    } else {
        let mode = match locked {
            Some(why) => div()
                .id("library-mode-lock")
                .opacity(0.6)
                .with_tooltip(why)
                .child(mode)
                .into_any_element(),
            None => mode.into_any_element(),
        };
        line = line.child(div().w(reserved).child(mode));
    }
    for tool in tools {
        if tool.width <= room {
            room -= tool.width;
            line = line.child(tool.button);
        } else {
            items.push(tool.item);
        }
    }
    items.extend(last);
    let id = more_id(&root.app.library).filter(|_| !items.is_empty());
    line.children(id.map(|id| {
        let menu = kit::MenuButton::more(id, "library-more", "this entry");
        let menu = items.into_iter().fold(menu, kit::MenuButton::item);
        div().flex_1().min_w_0().flex().justify_end().child(menu)
    }))
}

/// The state of the entry, its file, and the links to it.
fn file_line(root: &SplatRoot, width: f32, window: &Window) -> Option<AnyElement> {
    let library = &root.app.library;
    let note = library.open_note()?;
    let (icon, words, color) = library.status(&root.app.campaigns);
    let link = |text| kit::text::width(window, Type::Body, text) + S;
    let gone = matches!(library.disk, Some(DiskChange::Missing)) || note.manifest_gone;
    let obsidian =
        library.obsidian() && !gone && !matches!(library.disk, Some(DiskChange::Unreadable(_)));
    let mut needed = kit::text::width(window, Type::Small, &words) + Density::Read.control() + L;
    needed += link(if gone { "Show folder" } else { "Show file" });
    if obsidian {
        needed += link("Edit in Obsidian");
    }
    let status = kit::Status::new(icon, words, theme::color(color));
    let row = kit::h_flex()
        .when(f32::from(needed) > width, |row| row.flex_wrap())
        .gap(S)
        .min_w_0()
        .min_h(Density::Read.control())
        .child(kit::status(&status).flex_none().max_w_full());
    let Some(folder) = note.owner.root() else {
        return Some(row.into_any_element());
    };
    let moved = match &library.disk {
        Some(DiskChange::Moved { path, .. }) => Some(path),
        _ => None,
    };
    let relative = moved.unwrap_or(&note.path).clone();
    let path = folder.join(&relative);
    if gone {
        let folder = path.ancestors().skip(1).find(|folder| folder.is_dir());
        let url = folder.and_then(file_url);
        let deleted = note.manifest_gone && library.disk.is_none();
        let row = row
            .when(!deleted, |row| row.child(kit::secondary_text(relative)))
            .children(url.map(|url| {
                kit::link("library-show-folder", "Show folder")
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }));
        return Some(row.into_any_element());
    }
    let from = moved.map(|_| {
        let parent = Path::new(&note.path).parent().unwrap_or(Path::new(""));
        kit::secondary_text(format!("moved from {}/", parent.display()))
    });
    let shown = kit::text::path_line(Type::Small, theme::colors().muted, relative);
    let shown = div()
        .id("library-path")
        .min_w_0()
        .flex_shrink_1()
        .with_tooltip(path.display().to_string())
        .child(shown);
    let edit = obsidian.then(|| kit::OpenFile::Edit(path.clone()).link("library-obsidian"));
    let row = row
        .child(shown)
        .children(from)
        .children(edit)
        .child(kit::OpenFile::Show(path).link("library-show-file"));
    Some(row.into_any_element())
}

// What needs the DM's choice.

fn quiet_choice(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    blocked: Option<&'static str>,
    press: impl Fn(&mut SplatRoot) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    kit::Button::secondary(named(id), label)
        .density(Density::Read)
        .blocked(blocked)
        .on_click(kit::clicked(cx, press))
}

/// Why the entry cannot be read, and what repairs it.
fn problem(library: &Library, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let note = library.open_note()?;
    if let Some(fault) = &note.fault {
        let words = format!(
            "{} {}",
            fault.headline_naming("this file"),
            fault.recovery_with_try_again()
        );
        let again = |root: &mut SplatRoot| {
            root.app.library.reload(&root.ctx, &root.app.campaigns);
        };
        let again = quiet_choice("library-repair", "Try again", None, again, cx);
        let message = kit::Message::new(kit::Tone::Error, words).action(again);
        let details = technical_details(fault.system.clone());
        return Some(
            kit::v_flex()
                .gap(XS)
                .child(message)
                .child(details)
                .into_any_element(),
        );
    }
    let words = library.problem()?;
    let Some(repair) = library.manifest_repair() else {
        let message = kit::Message::new(kit::Tone::Error, words);
        let fix = |root: &mut SplatRoot| root.app.library.set_source(true);
        let fix = quiet_choice("library-repair", "Fix in editor", None, fix, cx);
        return Some(match library.source {
            true => message.into_any_element(),
            false => message.action(fix).into_any_element(),
        });
    };
    let (label, help) = match repair.exists {
        true => (
            format!("Replace with a basic {}", repair.path),
            Some(library::manifest_replace_help(&repair.path).to_string()),
        ),
        false => ("Write the manifest again".to_owned(), None),
    };
    let locked = library.page_locked();
    let write = |root: &mut SplatRoot| root.app.library.write_manifest();
    let message = kit::Message::new(manifest_fault_tone(repair.exists), words);
    let message = message.action(quiet_choice("library-repair", label, locked, write, cx));
    Some(
        kit::v_flex()
            .gap(XS)
            .child(message)
            .children(help.map(kit::help))
            .into_any_element(),
    )
}

fn technical_details(words: String) -> impl IntoElement {
    kit::v_flex()
        .gap(XS)
        .child(kit::secondary_text("Technical details"))
        .child(kit::text(Type::Small, theme::colors().faint, words))
}

/// What is wrong with the draft or the entry, each with its correction.
fn corrections(root: &mut SplatRoot, index: Index, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let library = &mut root.app.library;
    let mut lines = Vec::new();
    if library.source && library.disk.is_none() && !library.dirty() {
        lines.extend(problem(library, cx));
    }
    if let Some(why) = library.failure() {
        let message = kit::Message::new(kit::Tone::Error, why.to_owned());
        lines.push(message.into_any_element());
    }
    let mut warn = |words: String, action: kit::Button| {
        let message = kit::Message::new(kit::Tone::Warning, words).action(action);
        lines.push(message.into_any_element());
    };
    let broken = index.map_or_else(Vec::new, |index| library.broken_lines(index));
    for (line, words) in broken.into_iter().take(3) {
        let go = move |root: &mut SplatRoot| root.app.library.edit_line(line);
        let label = format!("Go to line {line}");
        let id = format!("library-line-{line}");
        warn(words, quiet_choice(id, label, None, go, cx));
    }
    for (key, label, value, words) in library.vitals() {
        let fix = move |root: &mut SplatRoot| root.app.library.use_vital(key, label, value);
        let id = format!("library-vital-{key}");
        warn(
            words,
            quiet_choice(id, format!("Use {value}"), None, fix, cx),
        );
    }
    if let Some((old, name)) = library.heading_fix() {
        let words = format!("The first heading says {old}, but the name is {name}.");
        let fix = |root: &mut SplatRoot| root.app.library.fix_heading();
        let label = format!("Use {name}");
        warn(words, quiet_choice("library-heading", label, None, fix, cx));
    }
    let locked = library.page_locked();
    let linked = index.map_or_else(Vec::new, |index| library.campaign_links(index));
    for (id, words, label) in linked {
        let copy = move |root: &mut SplatRoot| {
            root.app.library.copy_linked(id, &root.app.campaigns);
        };
        let element = format!("library-copy-linked-{id}");
        warn(words, quiet_choice(element, label, locked, copy, cx));
    }
    lines
}

/// The files that share the entry's id, and the ways to tell them apart.
fn duplicates(
    root: &mut SplatRoot,
    file: &FileId,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::QuietSection> {
    let repairs = root.app.library.repairs();
    if repairs.is_empty() {
        return None;
    }
    let locked = root.app.library.page_locked();
    let words = "These two files claim to be the same entry.";
    let mut section = kit::QuietSection::new(
        named(format!("library-duplicate-{file:?}")),
        "Repair duplicate entry",
    )
    .default_open(true)
    .child(kit::Message::new(kit::Tone::Warning, words));
    for (at, repair) in repairs.iter().enumerate() {
        let all = Arc::clone(&repairs);
        let press = move |root: &mut SplatRoot| {
            let app = &mut root.app;
            app.library.separate(&all[at].copies, &app.campaigns);
        };
        let id = format!("library-separate-{at}");
        let button = quiet_choice(id, repair.label.clone(), locked, press, cx);
        section = section
            .child(kit::button::line([button]))
            .children(repair.help.clone().map(kit::help));
    }
    Some(section)
}

/// The files that one link can mean.
fn link_choices(
    library: &Library,
    index: Index,
    cx: &mut Context<SplatRoot>,
) -> Option<impl IntoElement + use<>> {
    let choices = library.link_choices.as_ref()?;
    let mut line = kit::flex_row().flex_wrap().gap(S);
    for (at, (words, target)) in choices.rows.iter().enumerate() {
        let to = index.map(|index| index.entry_link(target.id, &target.file.1));
        let (id, target) = (named(format!("library-link-choice-{at}")), target.clone());
        let press = kit::clicked(cx, move |root| {
            if let Some((id, heading)) = root.app.library.choose_link(&target) {
                land_link(root, id, heading);
            }
        });
        line = line.child(kit::Link::object(id, words.clone(), to).on_click(press));
    }
    Some(line)
}

// The pane.

fn head(
    root: &mut SplatRoot,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let tools = if root.pages.library.find.is_open() {
        modes(&root.app.library, cx).0.in_menu(window, cx);
        kit::FindBar::new("library-find", &root.pages.library.find)
            .in_header()
            .placeholder("Find in entry")
            .into_any_element()
    } else {
        div()
            .min_h(theme::CONTROL_HEIGHT)
            .child(toolbar(root, window, cx))
            .into_any_element()
    };
    let library = &root.app.library;
    let whole = library.about_open() && library.choose_label(&root.app.campaigns).is_some();
    let save = library.editing().then(|| {
        let bar = kit::SaveBar::new("library", "Save entry", &library.save_state())
            .key(root.pages.save.on_page())
            .on_save(kit::clicked(cx, |root| root.app.library.save()))
            .on_discard(kit::clicked(cx, |root| root.app.library.discard()));
        div()
            .when(!library.source, |row| row.max_w(SOURCE_MEASURE))
            .child(bar)
    });
    let read_only = library.source && !library.editable();
    let actions = library.editable()
        && library.disk.is_none()
        && library.parsed().is_some_and(|parsed| parsed.empty_actions);
    let actions = actions.then_some(match library.source {
        true => "No actions yet. Add attacks under Actions.",
        false => "No actions yet. Choose Edit Markdown and add attacks under Actions.",
    });
    kit::v_flex()
        .w_full()
        .flex_none()
        .child(tools)
        .children(file_line(root, width, window))
        .children(whole.then(|| kit::help(WHOLE_PACKAGE)))
        .children(save)
        .children(read_only.then(|| kit::secondary_text(READ_ONLY)))
        .children(actions.map(kit::help))
}

fn entry(
    root: &mut SplatRoot,
    file: FileId,
    index: Index,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let campaign = root.app.campaigns.active_id();
    root.pages.library.show_file(campaign, &file);
    let library = &mut root.app.library;
    if let Some((_, found)) = library.lookup_match.take_if(|(at, _)| *at == file) {
        root.pages.library.find.restore_match(found, window, cx);
    }
    let head = head(root, width, window, cx);
    let library = &root.app.library;
    let (source, editable) = (library.source, library.editable());
    let comparing = library.disk.as_ref().map(|disk| disk.text().is_some());
    let (body, span) = if comparing.is_some() {
        (disk_body(library, &file, cx), LibraryWidth::Full)
    } else if source {
        let body = editor(root, &file, index, window, cx);
        match editable {
            true => (body, LibraryWidth::Full),
            false => (
                div()
                    .size_full()
                    .max_w(SOURCE_MEASURE)
                    .child(body)
                    .into_any_element(),
                LibraryWidth::Pair,
            ),
        }
    } else {
        read_body(root, &file, index, px(width), window, cx)
    };
    let fixed = comparing.unwrap_or(source);
    let duplicates = duplicates(root, &file, cx);
    let mut footer = corrections(root, index, cx);
    footer.extend(results(root, cx));
    let body = div()
        .w_full()
        .when(fixed, |view| view.h_full())
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|root, _, _, _| root.app.library.use_reader()),
        )
        .child(body);
    let id = named(format!("library-reader-{:?}-{}", file.0, file.1));
    let mut pane = kit::Pane::form(id, &kit::UndoScope::new("library-reader"))
        .header(head)
        .children(link_choices(&root.app.library, index, cx))
        .child(body);
    if let Some(section) = duplicates {
        pane = pane.review(section);
    }
    let pane = match fixed {
        true => pane.fixed(),
        false => pane.scroll(&root.pages.library.scroll),
    };
    let pane = pane
        .find_in_header(&root.pages.library.find)
        .messages(footer);
    let reader = kit::layer::scroll_room(pane.note_column(), px(0.));
    kit::tabs::scope(reader, "library-mode")
        .when_some(span.limit(), |reader, limit| reader.max_w(limit))
        .on_scroll(cx.listener(|root, _, _, _| root.app.library.use_reader()))
        .min_h_0()
        .into_any_element()
}

fn editor(
    root: &mut SplatRoot,
    file: &FileId,
    index: Index,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let key = format!("{:?}-{}", file.0, file.1);
    let state = &mut root.pages.library;
    let kept = state.editor.take().filter(|(kept, _)| *kept == key);
    let returning = kept.is_some();
    let (_, handle) = kept.unwrap_or_else(|| (key.clone(), kit::EditorHandle::new("", window, cx)));
    state.editor = Some((key.clone(), handle.clone()));
    let library = &mut root.app.library;
    let draft = library.draft.shared();
    if let Some(focus) = library.focus.take() {
        handle.show_words(draft.clone(), window, cx);
        handle.focus(window, cx);
        let focus = match focus {
            Focus::Kept if !returning => Focus::Body,
            focus => focus,
        };
        if let Some(at) = library.caret(focus) {
            handle.set_caret(at, cx);
        }
    }
    let id = named(format!("library-editor-{key}"));
    let revision = library.draft.revision();
    let find = &root.pages.library.find;
    find.search_editor(&id, &draft, revision, &handle, window, cx);
    let editable = library.editable();
    let entry = library
        .parsed()
        .and_then(|parsed| Some(NoteFile::of(parsed.entry.as_ref().ok()?)));
    let editor = kit::TextEditor::new(id, draft)
        .handle(&handle)
        .name("Markdown editor")
        .mono()
        .fill()
        .read_only(!editable)
        .follow_links(entry)
        .on_note_link(follow_note(index, cx))
        .on_change(cx.listener(move |root, words: &str, _, cx| {
            if editable {
                root.app.library.edit_draft(words);
                cx.notify();
            }
        }));
    div().size_full().pt(XS).child(editor).into_any_element()
}

fn read_body(
    root: &mut SplatRoot,
    file: &FileId,
    index: Index,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, LibraryWidth) {
    let library = &root.app.library;
    let (Some(note), Some(parsed)) = (library.open_note(), library.parsed()) else {
        return (div().into_any_element(), LibraryWidth::Pair);
    };
    let entry = parsed.entry.as_ref().ok();
    let problem = problem(library, cx).map(|problem| div().pt(L).pb(L).child(problem));
    let head = kit::v_flex()
        .w_full()
        .max_w(READER_MEASURE)
        .pt(XS)
        .child(title_with_art(
            &library.title(),
            &library.kind_line(),
            entry,
            cx,
        ))
        .children(problem);
    let open = kit::on_edit(cx, |root, link: &EntryLink| {
        let library = &mut root.app.library;
        library.open_link_to(link.id, &link.path, link.owner.as_deref());
    });
    let source = Source {
        path: note.path.clone(),
        owner: note.owner.label(),
        folder: Some(crate::lookup::Folder::from(&file.0)),
    };
    let owner = named(format!("library-body-{}", library.selected().unwrap_or(0)));
    let (name, words) = (note.name().to_owned(), Arc::clone(&parsed));
    let state = &root.pages.library;
    let revision = parsed.revision;
    let mut reader = EntryView::new(
        owner.clone(),
        (revision, revision),
        move || {
            let entry = words.entry.as_ref().ok();
            let body = entry.map_or("", |entry| entry.body.as_ref());
            EntryText::read(&name, entry, words.reading.clone(), body, source)
        },
        Rc::new(NoLinks),
    )
    .library()
    .empty_value_block(false)
    .on_open(move |link, window, cx| open(link, window, cx))
    .on_own_note(follow_note(index, cx))
    .destinations(destinations(index, cx))
    .jump_in(&state.scroll)
    .lands(state.asked.landing())
    .find(&state.find);
    if library.editable() {
        reader = reader.on_fix_line(kit::on_edit(cx, |root, line: &usize| {
            root.app.library.edit_line(*line);
        }));
    }
    let (reader, span) = match &library.loaded {
        Some(links) => reader.render_with(links, room, window, cx),
        None => reader.render_with(&NoLinks, room, window, cx),
    };
    let body = kit::v_flex()
        .w_full()
        .relative()
        .child(kit::markdown::select::entry(owner, entry.map(NoteFile::of)))
        .child(head)
        .child(reader)
        .child(kit::markdown::select::end())
        .into_any_element();
    (body, span)
}

/// The draft beside the file that changed under it, and the choice between them.
fn disk_body(library: &Library, file: &FileId, cx: &mut Context<SplatRoot>) -> AnyElement {
    let (Some(disk), Some(words)) = (&library.disk, library.disk_words()) else {
        return div().into_any_element();
    };
    let draft = library.draft.shared();
    let seen = disk.clone();
    let choose = cx.listener(move |root, choice: &crate::design::DraftChoice, _, cx| {
        let library = &mut root.app.library;
        // The file changed again after this was drawn.
        if library.disk.as_ref() == Some(&seen) {
            match choice {
                crate::design::DraftChoice::Keep => library.keep_draft(),
                crate::design::DraftChoice::Discard => library.lose_draft(),
            }
        }
        cx.notify();
    });
    let (tone, risk) = match disk {
        DiskChange::Unreadable(_) => (kit::Tone::Error, kit::outcome::DraftRisk::Undo),
        DiskChange::Missing => (kit::Tone::Warning, kit::outcome::DraftRisk::Missing),
        _ => (kit::Tone::Warning, kit::outcome::DraftRisk::Write),
    };
    let (keep, lose) = disk.choices();
    let message = kit::Message::new(tone, words)
        .copy_draft("library-copy-draft", draft.clone())
        .draft_choices(
            ("library-disk-keep", keep),
            ("library-disk-lose", lose),
            risk,
            choose,
        );
    let body = kit::v_flex().w_full().gap(S).child(message);
    let c = theme::colors();
    match (disk, disk.text()) {
        (DiskChange::Unreadable(fault), _) => body.child(technical_details(fault.system.clone())),
        (_, Some(text)) => {
            let id = named(format!("library-comparison-{file:?}"));
            let comparison = kit::DraftComparison::new(id, draft, text.clone()).source();
            let comparison = div().flex_1().min_h_0().child(comparison);
            body.size_full()
                .child(kit::target(comparison, "Library file comparison"))
        }
        _ => body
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
                    .child(SharedString::from(draft)),
            ),
    }
    .into_any_element()
}

// Links in the entry's words.

fn destinations(
    index: Index,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&LinkTarget, Option<&NoteFile>, &gpui::App) -> Option<Destination> + 'static {
    let (index, root) = (index.cloned(), cx.entity().downgrade());
    move |target, _, cx| {
        let index = index.as_ref()?;
        match target {
            LinkTarget::Note(note) => {
                let root = root.upgrade()?;
                Some(root.read(cx).app.library.note_destination(note, index))
            }
            LinkTarget::Lookup(words) => Some(index.bold_name(words)),
            _ => None,
        }
    }
}

fn follow_note(
    index: Index,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&str, &mut Window, &mut gpui::App) + 'static {
    let index = index.cloned();
    cx.listener(move |root, note: &str, _, cx| {
        let Some(index) = index.as_deref() else {
            return;
        };
        let library = &mut root.app.library;
        library.dismiss_links();
        let to = library.note_destination(note, index);
        let here = library.in_open_file(&to);
        match to {
            Destination::Object { id, path, heading } => {
                if here || library.open_link_to(id, &path, None) {
                    land_link(root, id, heading);
                }
            }
            Destination::Several { .. } => library.offer_links(note, index),
            Destination::Timeline(ref id) if root.app.timeline.position(id).is_some() => {
                root.app.lookup.open_destination(&to);
            }
            Destination::Timeline(_) => library.missing_event(),
            Destination::Nothing { .. } | Destination::Pending(_) => {}
        }
        cx.notify();
    })
}

/// Scroll to the heading of a followed link, in Lookup or in the reader.
fn land_link(root: &mut SplatRoot, id: Uuid, heading: Option<String>) {
    if root.app.library.peek_id() == Some(id) {
        let column = root.pages.lookup.jump.scroll(id);
        root.pages.lookup.jump.asked.ask(id, id, heading, &column);
    } else if let Some(reading) = root.app.library.reading()
        && reading.id == id
    {
        let state = &mut root.pages.library;
        state.show_file(root.app.campaigns.active_id(), &reading.file);
        let column = state.scroll.clone();
        state.asked.ask(reading, id, heading, &column);
    }
}
