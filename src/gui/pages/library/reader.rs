//! The open entry: its tools, its file, the reader or the editor, and what needs the DM's choice.
use super::{
    acts::{self, Act, Offer},
    fields, forms, results,
};
use crate::content_workspace::manifest_fault_tone;
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::{
    encounters::add_to,
    party,
    reader::entry::{
        EntryLink, EntryText, EntryView, LibraryWidth, Source, sheet_read, title_with_art,
    },
    screen::placement,
};
use crate::gui::theme::{self, Density, HAIRLINE_WIDTH, L, READER_MEASURE, S, Type, TypeExt, XS};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{self, DiskChange, FileId, Focus, Library, Mode, Note, view::NoLinks};
use crate::lookup::{ContentIndex, NoteFile, card::Destination};
use crate::markdown_view::LinkTarget;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use std::sync::Arc;
use uuid::Uuid;

const SOURCE_MEASURE: Pixels = px(library::EDITOR_MAX_WIDTH);
const DRAFT_EDITOR: &str = "LibraryDraftEditor";
const WITH_FILE: &str = "LibraryDraftWithFile";
const WITHOUT_FILE: &str = "LibraryDraftWithoutFile";
const COPY_DRAFT: &str = "library-copy-draft";
/// The room of the menu button at the end of the tools.
const MORE: Pixels = px(24. + 8.);
const WHOLE_PACKAGE: &str = "The campaign then uses every entry here, also the ones that you add later. Splat saves this at once.";

type Index<'a> = Option<&'a Arc<ContentIndex>>;

pub(super) fn pane(
    root: &mut SplatRoot,
    index: Index,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (id, body) = if let Some(form) = forms::active(root, window, cx) {
        ("library-form", form)
    } else if let Some(file) = root.app.library.open_note().map(Note::file) {
        return entry(root, file, index, width, window, cx);
    } else {
        let library = &root.app.library;
        let campaigns = &root.app.campaigns;
        let asked = library.view.searching() || !library.view.filter().is_empty();
        let rows = library.found().map_or(0, |found| found.len());
        let active = root.pages.library.keys.active(rows);
        let words: SharedString = if let Some(name) = library.waits_for_enter(active) {
            format!("Press Enter to open “{name}”.").into()
        } else if asked && library.found().is_some_and(|found| found.is_empty()) {
            "Change the search or filters to see entries.".into()
        } else if library.total() == 0 {
            "Your first entry opens here.".into()
        } else if campaigns.active_id().is_some() || !campaigns.modules().is_empty() {
            "Choose one from the list, or make a new one.".into()
        } else {
            "Choose one from the list.".into()
        };
        let next = super::header::campaign_first(root, cx);
        let empty = kit::empty_state(icons::LIBRARY, "No entry open", words, next);
        ("library-empty-reader", empty.into_any_element())
    };
    let pane = kit::Pane::new(id).child(body).messages(results(root, cx));
    div()
        .size_full()
        .max_w(LibraryWidth::pair())
        .child(pane)
        .into_any_element()
}

/// An open menu closes when the file gets another entry.
fn more_id(library: &Library) -> Option<ElementId> {
    let note = library.open_note()?;
    let (file, id) = (note.file(), note.entry.as_ref().map(|entry| entry.id));
    Some(ElementId::from(format!("library-more-{file:?}-{id:?}")))
}

pub(crate) fn dismiss_more(root: &SplatRoot, window: &mut Window, cx: &mut gpui::App) {
    if root.app.page == crate::Page::Library
        && let Some(id) = more_id(&root.app.library)
        && kit::menu::is_open(&id, window, cx)
    {
        kit::menu::close_open_popup(window, cx);
    }
}

struct Tool {
    button: AnyElement,
    width: Pixels,
    item: kit::MenuItem,
    counter: Option<kit::Stepper>,
}

/// A tool for an act on the open entry. The pin is also a source to drag. With `counts`, the number
/// of creatures stands beside it.
fn tool(
    root: &SplatRoot,
    target: &acts::Target,
    offer: Offer,
    counts: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Tool {
    let (act, target) = (offer.act, target.clone());
    let press = cx.listener(move |root, _, window, cx| acts::run(root, &target, act, window, cx));
    let press = std::rc::Rc::new(press);
    let click = std::rc::Rc::clone(&press);
    let entry = root.app.library.open_note();
    let entry = entry.and_then(|note| note.entry.as_ref());
    let label = offer.menu_label(root, entry.map(|it| it.id));
    let item = kit::MenuItem::new(label)
        .accessible_name(offer.name.clone())
        .blocked(offer.blocked.clone())
        .on_click(move |event, window, cx| click(event, window, cx));
    let item = offer.icon.into_iter().fold(item, kit::MenuItem::icon);
    let id = format!("library-act-{act:?}");
    let button = kit::Button::quiet(id, offer.label).density(Density::Read);
    let button = offer.icon.into_iter().fold(button, kit::Button::icon);
    let width = button.width(window) + S;
    let button = button.name(offer.name).blocked(offer.blocked.clone());
    let pin = entry.filter(|_| act == Act::Pin);
    let pin = pin.and_then(|entry| {
        let button = placement::pin_control("library-pin");
        placement::pin_button(root, entry.id, offer.blocked, button, cx)
    });
    let button = pin.unwrap_or_else(|| {
        let button = button.on_click(move |event, window, cx| press(event, window, cx));
        button.into_any_element()
    });
    let counter = entry
        .filter(|_| counts)
        .and_then(|entry| add_to::counter(root, add_to::From::Library, entry.id, window, cx));
    let extra = counter
        .as_ref()
        .map_or(px(0.), |_| add_to::counter_width(window) + XS);
    Tool {
        button,
        width: width + extra,
        item,
        counter,
    }
}

fn modes(library: &Library, cx: &mut Context<SplatRoot>) -> kit::Segmented {
    let (modes, shown) = (library.modes(), library.mode());
    let at = modes.iter().position(|(mode, _)| *mode == shown);
    let labels = modes.iter().map(|(_, label)| *label);
    kit::Segmented::new("library-mode", labels, at.unwrap_or(0)).on_select(kit::on_edit(
        cx,
        |root, at: &usize| {
            let library = &mut root.app.library;
            if let Some((mode, _)) = library.modes().get(*at) {
                library.show_as(*mode);
            }
        },
    ))
}

/// The tools on one line: what does not fit goes into the menu at its end.
fn toolbar(
    root: &mut SplatRoot,
    initial_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let library = &root.app.library;
    let unread = library.open_note().is_some_and(|note| note.fault.is_some());
    let mut tools = Vec::new();
    let mut last = Vec::new();
    if let (Some(at), Some(note)) = (library.selected(), library.open_note()) {
        let target = acts::target(note);
        // The first act that uses the number has it: a later one can go into the menu.
        let mut number = true;
        for offer in acts::offers(root, at) {
            let act = offer.act;
            // The ways to show the entry stand before the tools.
            if act == Act::Edit {
                continue;
            }
            let counts = matches!(act, Act::AddToDraft | Act::Fight) && std::mem::take(&mut number);
            let tool = tool(root, &target, offer, counts, window, cx);
            match act {
                Act::Rename => last.push(tool.item),
                Act::Delete => last.push(tool.item.removal().destructive()),
                _ => tools.push(tool),
            }
        }
    }
    let mode = modes(&root.app.library, cx);
    let reserved = if unread { px(0.) } else { mode.width(window) };
    // On the first draw Enter needs the same Tab stop as the measured toolbar.
    let width = window.use_keyed_state("library-toolbar-width", cx, move |_, _| initial_width);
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
    // A long destination can send every action to More. Keep its count in the toolbar.
    let counter = tools
        .first_mut()
        .filter(|tool| tool.width > room)
        .and_then(|tool| tool.counter.take());
    let keep = counter.as_ref().map_or(px(0.), |_| {
        kit::measure::width(window, Type::Small, "Count") + XS + add_to::counter_width(window) + S
    });
    let mut items = Vec::new();
    if unread {
        // A file that Splat cannot read has no words to show or edit.
    } else if room < keep {
        mode.in_menu(window, cx);
        let shown = root.app.library.mode();
        for (mode, label) in root.app.library.modes() {
            let press = kit::clicked(cx, |root| root.app.library.show_as(*mode));
            let item = kit::MenuItem::new(*label).checked(shown == *mode);
            items.push(item.on_click(press));
        }
    } else {
        line = line.child(div().w(reserved).child(mode));
    }
    // The first tool that does not fit takes the later ones with it, so that the order stays.
    let fits = tools.iter().take_while(|tool| {
        room -= tool.width;
        room >= px(0.)
    });
    let rest = tools.split_off(fits.count());
    line = line.children(
        tools
            .into_iter()
            .map(|tool| add_to::counted(tool.button, tool.counter)),
    );
    if let Some(counter) = counter {
        line = line.child(
            kit::h_flex()
                .gap(XS)
                .child(kit::secondary_text("Count"))
                .child(counter),
        );
    }
    items.extend(rest.into_iter().map(|tool| tool.item));
    items.extend(last);
    let id = more_id(&root.app.library).filter(|_| !items.is_empty());
    line.children(id.map(|id| {
        let menu = kit::MenuButton::more(id, "library-more", "this entry");
        let menu = items.into_iter().fold(menu, kit::MenuButton::item);
        div().flex_1().min_w_0().flex().justify_end().child(menu)
    }))
}

/// The state of the entry, its file, and the links to it.
fn file_line(
    root: &SplatRoot,
    width: f32,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let library = &root.app.library;
    let note = library.open_note()?;
    let (icon, words, color) = library.status(&root.app.campaigns);
    let link = |text| kit::measure::exact_width(window, Type::Body, text) + S;
    let gone = note.manifest_gone()
        || library.owner_refused()
        || matches!(
            library.disk,
            Some(DiskChange::Missing | DiskChange::Looking(_))
        );
    let obsidian = library.obsidian
        && note.fault.is_none()
        && !gone
        && !matches!(library.disk, Some(DiskChange::Unreadable(_)));
    let mut needed =
        kit::measure::exact_width(window, Type::Small, &words) + Density::Read.control() + L;
    needed += link("Show file");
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
    let (owner, moved) = match &library.disk {
        Some(DiskChange::Moved { owner, path, .. }) => (owner, Some(path)),
        _ => (&note.owner, None),
    };
    let Some(folder) = owner.root() else {
        // The words that stop the DM have the way on beside them.
        let copy = library.selected().is_some_and(|at| {
            let mut offers = acts::offers(root, at).into_iter();
            offers.any(|offer| offer.act == Act::Copy && offer.blocked.is_none())
        });
        let target = acts::target(note);
        let copy = copy.then(|| {
            kit::Link::new("library-copy-to-edit", "Copy to edit…").on_click(cx.listener(
                move |root, _, window, cx| acts::run(root, &target, Act::Copy, window, cx),
            ))
        });
        return Some(row.children(copy).into_any_element());
    };
    let relative = moved.unwrap_or(&note.path).clone();
    let path = folder.join(&relative);
    if gone {
        return Some(row.child(kit::secondary_text(relative)).into_any_element());
    }
    let relative = library.moved_paths().map_or(relative, |(_, to)| to);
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
        .children(edit)
        .child(kit::OpenFile::Show(path).link("library-show-file"));
    Some(row.into_any_element())
}

fn quiet_choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    blocked: Option<&'static str>,
    press: impl Fn(&mut SplatRoot) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    kit::Button::secondary(id, label)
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
        let again = super::try_again("library-repair", cx);
        let message = kit::Message::new(kit::Tone::Error, words).action(again);
        return Some(message.into_any_element());
    }
    let words = library.problem()?;
    if note.occupied_manifest() {
        return Some(kit::Message::new(kit::Tone::Error, words).into_any_element());
    }
    let Some(repair) = library.manifest_repair() else {
        let mut message = kit::Message::new(kit::Tone::Error, words);
        if let Some(id) = library.registered_campaign_id() {
            let advice = format!(
                "Check that this file belongs to the campaign before you change splat_id. The registered ID is {id}."
            );
            message = message.detail(kit::secondary_text(advice)).copy_named(
                "library-copy-campaign-id",
                "Copy campaign ID",
                id.to_string(),
            );
        }
        if library.lost_lines() {
            let add = |root: &mut SplatRoot| root.app.library.add_lost_lines();
            let label = "Add the missing lines";
            message = message.action(quiet_choice("library-add-lines", label, None, add, cx));
        }
        let fix = |root: &mut SplatRoot| root.app.library.set_source(true);
        let fix = quiet_choice("library-repair", "Fix in editor", None, fix, cx);
        return Some(match library.source {
            true => message.into_any_element(),
            false => message.action(fix).into_any_element(),
        });
    };
    let locked = library.open_locked();
    let write = |root: &mut SplatRoot| root.app.library.write_manifest();
    let message = kit::Message::new(manifest_fault_tone(repair.seen.is_some()), words);
    let message = message.action(quiet_choice(
        "library-repair",
        repair.label(),
        locked,
        write,
        cx,
    ));
    Some(
        kit::v_flex()
            .gap(XS)
            .child(message)
            .children(repair.help().map(kit::help))
            .into_any_element(),
    )
}

/// What is wrong with the draft or the entry, each with its correction.
fn corrections(root: &mut SplatRoot, index: Index, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let library = &mut root.app.library;
    let mut lines = Vec::new();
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
    for (label, words) in library.words_outside() {
        let words = format!("A table cannot hold the words in “{label}”: {words}");
        let id = format!("library-drop-{label}");
        let name = format!("Discard words in {label}");
        let drop = move |root: &mut SplatRoot| root.app.library.drop_words(&label);
        warn(
            words,
            quiet_choice(id, "Discard these words", None, drop, cx).name(name),
        );
    }
    for (at, line) in library.corrections().into_iter().enumerate() {
        let (words, label) = (line.0.clone(), format!("Use {}", line.1));
        let correct = move |root: &mut SplatRoot| root.app.library.correct(&line);
        let id = format!("library-correct-{at}-{label}");
        warn(words, quiet_choice(id, label, None, correct, cx));
    }
    let locked = library.open_locked();
    let linked = index.map_or_else(Vec::new, |index| library.campaign_links(index));
    for (id, words, label) in linked {
        let copy = move |root: &mut SplatRoot| {
            root.app.library.copy_linked(id, &root.app.campaigns);
        };
        let element = format!("library-copy-linked-{id}");
        let button = quiet_choice(element, label, locked, copy, cx)
            .fit()
            .of_line(words.clone());
        warn(words, button);
    }
    lines
}

/// The files that share the entry's id, and the ways to tell them apart.
fn duplicates(
    root: &mut SplatRoot,
    file: &FileId,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Section> {
    let repairs = root.app.library.repairs();
    if repairs.is_empty() {
        return None;
    }
    let locked = root.app.library.open_locked();
    let count = repairs[0].files;
    let words = match count {
        2 => "These two files claim to be the same entry.".to_owned(),
        _ => format!("{count} files have a matching ID or key."),
    };
    let mut section = kit::QuietSection::new(
        format!("library-duplicate-{file:?}"),
        "Repair duplicate entry",
    )
    .open(true)
    .child(kit::Message::new(kit::Tone::Warning, words));
    for (at, repair) in repairs.iter().enumerate() {
        let all = Arc::clone(&repairs);
        let press = move |root: &mut SplatRoot| {
            crate::gui::pages::world::protect(root);
            let app = &mut root.app;
            app.library.separate(&all[at], &app.campaigns);
        };
        let id = format!("library-separate-{}", repair.label);
        let button = quiet_choice(id, "Separate", locked, press, cx).name(repair.label.clone());
        section = section.child(kit::button::file_choice(
            button,
            repair.target.clone(),
            repair.help.clone(),
        ));
    }
    Some(section)
}

fn choice_id(words: &str) -> ElementId {
    format!("library-link-choice-{words}").into()
}

/// The files that one link can mean.
fn link_choices(
    library: &Library,
    index: Index,
    cx: &mut Context<SplatRoot>,
) -> Option<impl IntoElement + use<>> {
    let choices = library.link_choices.as_ref()?;
    let mut line = kit::v_flex();
    if choices.copies {
        line = line.child(kit::Message::new(
            kit::Tone::Warning,
            "These files share an ID. Inspect a file to repair the duplicate entry.",
        ));
    }
    for (words, target) in &choices.rows {
        let to = index
            .filter(|_| !choices.copies)
            .map(|index| index.entry_link(target.id, &target.file.1));
        let (id, target) = (choice_id(words), target.clone());
        let press = kit::clicked(cx, move |root| {
            if let Some((id, heading)) = root.app.library.choose_link(&target) {
                land_link(root, id, heading);
            }
        });
        line = line.child(
            kit::Link::object(id, words.clone(), to)
                .wrap()
                .on_click(press),
        );
    }
    Some(line)
}

fn head(
    root: &mut SplatRoot,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let tools = if root.pages.library.find.is_open() {
        modes(&root.app.library, cx).in_menu(window, cx);
        kit::FindBar::new("library-find", &root.pages.library.find)
            .in_header()
            .placeholder("Find in entry")
            .into_any_element()
    } else {
        div()
            .min_h(theme::CONTROL_HEIGHT)
            .child(toolbar(root, px(width), window, cx))
            .into_any_element()
    };
    let library = &root.app.library;
    let about = library.selected().filter(|_| library.about_open());
    let whole = about.and_then(|at| library.choose_label(at, &root.app.campaigns));
    let whole = whole.is_some();
    let save = library.editing().then(|| {
        let bar = kit::SaveBar::new("library", "Save entry", &library.save_state())
            .local_draft()
            .key(root.pages.save.on_page())
            .on_save(kit::clicked(cx, |root| root.app.library.save()))
            .on_discard(kit::clicked(cx, |root| root.app.library.discard()));
        div()
            .when(!library.source, |row| row.max_w(SOURCE_MEASURE))
            .child(bar)
    });
    let shown = library.source && library.disk.is_none() && !library.dirty();
    let problem = shown.then(|| problem(library, cx)).flatten();
    let gaps = library
        .parsed()
        .filter(|_| library.editable() && library.disk.is_none());
    let gaps = gaps.filter(|parsed| !parsed.gaps.is_empty()).map(|parsed| {
        let words = format!("Not set yet: {}.", parsed.gaps.join(", "));
        let add = (!library.source).then(|| {
            let label = match library.opens_form() {
                true => format!("Add {}", parsed.gaps[0]),
                false => "Add in Markdown".into(),
            };
            kit::Link::new("library-add-gap", label)
                .small()
                .on_click(kit::clicked(cx, |root| root.app.library.edit_gap()))
        });
        let line = kit::wrapping_row().gap_x(S);
        line.child(kit::help(words)).children(add)
    });
    kit::pane_step::reader(kit::v_flex())
        .w_full()
        .flex_none()
        .child(tools)
        .children(file_line(root, width, window, cx))
        .children(whole.then(|| kit::help(WHOLE_PACKAGE)))
        .children(save)
        .children(problem)
        .children(gaps)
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
    let library = &mut root.app.library;
    if let Some((_, target)) = library.lookup_target.take().filter(|(at, _)| *at == file) {
        match target {
            library::LookupTarget::Match(found) => {
                library.jump(&file, None);
                root.pages.library.find.restore_match(found, window, cx);
            }
            library::LookupTarget::Heading(id, words) => land_link(root, id, Some(words)),
        }
    }
    let passage = root.app.library.passage(&file);
    root.pages.library.show_file(campaign, &file, passage.id);
    let head = head(root, width, window, cx);
    let comparing = root
        .app
        .library
        .disk
        .as_ref()
        .map(|disk| disk.text().is_some());
    // The editor and each comparison have different focus paths. A second
    // file check can show the draft alone while it looks for a move.
    let context = match comparing {
        Some(true) => Some(WITH_FILE),
        Some(false) => Some(WITHOUT_FILE),
        None => root.app.library.source.then_some(DRAFT_EDITOR),
    };
    if comparing.is_some()
        && [DRAFT_EDITOR, WITH_FILE, WITHOUT_FILE]
            .into_iter()
            .any(|old| Some(old) != context && kit::field::in_context(old, window))
        && !root.modal_open(window, cx)
    {
        kit::pane_step::request(COPY_DRAFT.into(), window, cx);
    }
    let library = &mut root.app.library;
    let (source, editable) = (library.source, library.editable());
    let (body, span) = if comparing.is_some() {
        (disk_body(library, &file, cx), LibraryWidth::Full)
    } else if library.mode() == Mode::Form {
        let body = fields::form(root, &file, index, px(width), window, cx);
        (body, LibraryWidth::Full)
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
    let mut footer = Vec::new();
    if let Some(choices) = link_choices(&root.app.library, index, cx) {
        footer.push(choices.into_any_element());
    }
    footer.extend(corrections(root, index, cx));
    footer.extend(results(root, cx));
    let body = div()
        .w_full()
        .when(fixed, |view| view.h_full())
        .when_some(context, |view, context| view.key_context(context))
        .child(body);
    let id = format!("library-reader-{:?}-{}", file.0, file.1);
    let mut pane = kit::Pane::new(id).header(head).child(body);
    if let Some(section) = duplicates {
        pane = pane.review(section);
    }
    let pane = match fixed {
        true => pane.fixed(),
        false => pane.scroll(&root.pages.library.scroll),
    };
    let pane = pane
        .find_in_header(&root.pages.library.find, root.app.library.title())
        .messages(footer);
    let reader = kit::layer::scroll_room(pane.note_column(), px(0.));
    let reader = kit::panes::on_read(reader, cx, |root| {
        if root.app.library.use_reader() {
            // A link can leave this visit before another frame draws it.
            root.places.observe_from(&root.app, None);
        }
    });
    kit::tabs::scope(reader, "library-mode")
        .when_some(span.limit(), |reader, limit| reader.max_w(limit))
        .min_h_0()
        .into_any_element()
}

/// The editor of the open entry with its history, and whether it was there before.
pub(super) fn editor_handle(
    root: &mut SplatRoot,
    key: &str,
    words: &SharedString,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (kit::EditorHandle, bool) {
    let state = &mut root.pages.library;
    // A new entry can take the path of one that is gone. It gets its own history.
    let note = root.app.library.open_note();
    let id = note.and_then(|note| Some(note.entry.as_ref()?.id));
    let (campaign, _, passage) = state.places.last().expect("an editor has a visit").0;
    let mut now = super::EditorVisit {
        campaign,
        key: key.to_owned(),
        entry: id,
        passage,
    };
    let kept = state.editor.take().and_then(|(old, handle)| {
        let other = old.entry.zip(id).is_some_and(|(of, id)| of != id);
        let reuse = old.campaign == campaign && old.key == key && !other;
        if reuse {
            now.entry = id.or(old.entry);
        }
        // Saving a repair can give the open file its id without starting another visit.
        let same = reuse && old.passage == passage;
        if !same {
            let limit = crate::places::KEPT + 1;
            *crate::gui::pages::world::reader::recent(
                &mut state.carets,
                old,
                limit,
                usize::default,
            ) = handle.caret(cx);
        }
        reuse.then_some((handle, same))
    });
    let (handle, mut returning) =
        kept.unwrap_or_else(|| (kit::EditorHandle::new(window, cx), false));
    if !returning && let Some((_, at)) = state.carets.iter().find(|(at, _)| *at == now) {
        handle.show_words(words.clone(), window, cx);
        handle.set_caret(*at, cx);
        returning = true;
    }
    state.editor = Some((now, handle.clone()));
    (handle, returning)
}

fn editor(
    root: &mut SplatRoot,
    file: &FileId,
    index: Index,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let key = format!("{:?}-{}", file.0, file.1);
    let draft = SharedString::from(root.app.library.draft.shared());
    let (handle, returning) = editor_handle(root, &key, &draft, window, cx);
    let library = &mut root.app.library;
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
    let id = ElementId::from(format!("library-editor-{key}"));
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
    let member = entry
        .filter(|entry| {
            matches!(note.owner, library::Owner::Campaign(_))
                && crate::encounter_run::party_member(entry)
        })
        .and_then(|entry| {
            let host = party::sheet::Host::Reader {
                key: "library".into(),
                find: root.pages.library.find.clone(),
                open: std::rc::Rc::new(kit::on_edit(
                    cx,
                    |root: &mut SplatRoot, to: &Destination| {
                        root.app.notes_give_way();
                        root.app.lookup.open_destination(to);
                    },
                )),
            };
            party::shown_member(root, entry.id, &host, room, cx)
        });
    let mut subtitle = entry
        .filter(|_| member.is_none())
        .and_then(sheet_read)
        .unwrap_or_else(|| library.kind_line());
    if member.is_some()
        && let Some(armor) = party::member_armor(root, note)
    {
        subtitle.push_str(" · ");
        subtitle.push_str(&armor);
    }
    let problem = problem(library, cx).map(|problem| div().pt(L).pb(L).child(problem));
    let head = kit::v_flex()
        .w_full()
        .max_w(READER_MEASURE)
        .pt(XS)
        .child(title_with_art(&library.title(), &subtitle, entry, cx))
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
    let owner = ElementId::from(format!("library-body-{}", library.selected().unwrap_or(0)));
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
        Arc::new(NoLinks),
    )
    .library(&state.columns)
    .member(member)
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
fn disk_body(library: &mut Library, file: &FileId, cx: &mut Context<SplatRoot>) -> AnyElement {
    let draft = library.draft_for_review();
    let (Some(disk), Some(words)) = (&library.disk, library.disk_words()) else {
        return div().into_any_element();
    };
    let seen = disk.clone();
    let edit = library.edit_before_save();
    let choose = cx.listener(move |root, choice: &crate::design::DraftChoice, _, cx| {
        let library = &mut root.app.library;
        // The file changed again after this was drawn.
        if library.disk.as_ref() == Some(&seen)
            && library.edit_before_save().is_some() == edit.is_some()
        {
            match choice {
                crate::design::DraftChoice::Keep => library.keep_draft(),
                crate::design::DraftChoice::Discard => library.lose_draft(),
            }
        }
        cx.notify();
    });
    let (tone, risk) = match disk {
        DiskChange::Unreadable(_) => (kit::Tone::Error, kit::message::DraftRisk::Undo),
        DiskChange::Missing => (kit::Tone::Warning, kit::message::DraftRisk::Undo),
        DiskChange::Moved { .. } => {
            let target = library.moved_paths().map(|(_, to)| to);
            let risk = target.map_or(kit::message::DraftRisk::Write, |to| {
                kit::message::DraftRisk::WriteTo(to.into())
            });
            (kit::Tone::Warning, risk)
        }
        _ => (kit::Tone::Warning, kit::message::DraftRisk::Write),
    };
    let mut message = kit::Message::new(tone, words).copy_draft(COPY_DRAFT, draft.clone());
    if let Some((keep, lose)) = disk.choices() {
        let (keep, risk) = if let Some(help) = edit {
            message = message.detail(kit::secondary_text(help));
            ("Resume editing".to_owned(), kit::message::DraftRisk::Undo)
        } else {
            (keep, risk)
        };
        let (keep, lose) = (("library-disk-keep", keep), ("library-disk-lose", lose));
        message = message.draft_choices(keep, lose, risk, choose);
    }
    let body = kit::v_flex().w_full().gap(S).child(message);
    let c = theme::colors();
    match (disk, disk.text()) {
        (_, Some(text)) => {
            let id = format!("library-comparison-{file:?}");
            let comparison = kit::DraftComparison::new(id, draft, text.clone())
                .note_file()
                .source();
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

pub(super) fn follow_note(
    index: Index,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&str, &mut Window, &mut gpui::App) + 'static {
    let index = index.cloned();
    cx.listener(move |root, note: &str, window, cx| {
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
            Destination::Several {
                files,
                words,
                heading,
            } => {
                library.offer_links(files, words, heading, index.generation());
                if let Some((first, _)) = library.link_choices.as_ref().and_then(|c| c.rows.first())
                {
                    kit::pane_step::request(choice_id(first), window, cx);
                }
            }
            Destination::Timeline(ref id) if root.app.timeline.position(id).is_some() => {
                root.app.lookup.open_destination(&to);
            }
            Destination::Timeline(_) => library.missing_event(),
            Destination::Canvas(_) => {
                root.app.lookup.open_destination(&to);
            }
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
        let library = &mut root.app.library;
        let passage = if heading.is_some() {
            library.jump(&reading.file, heading.as_deref())
        } else {
            library.passage(&reading.file)
        };
        state.show_file(root.app.campaigns.active_id(), &reading.file, passage.id);
        let column = state.scroll.clone();
        state.asked.ask(reading, id, heading, &column);
    }
}
