//! The list of the Library: the scope, the sections, the search with its filter, and the rows.
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Density, FOCUS_WIDTH, M, S, SCROLL_BAR_WIDTH, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::facts::{self, Fact, Sort};
use crate::library::{EntryRow, Form, Library, Reveal, Rows, Scope, Section};
use crate::lookup::{ContentIndex, EntryFile};
use gpui::{
    AnyElement, App, Context, Div, ElementId, FocusHandle, IntoElement, ParentElement, Pixels,
    ScrollStrategy, SharedString, Styled, Window, div, prelude::*, px, relative,
};
use splat_content::content::creature_filter::{Facet, Filter};
use std::{rc::Rc, sync::Arc};

const SECTION_MENU: &str = "library-section";
pub(super) const SEARCH_HINT: &str = "Search name or text…";

pub(super) fn scope_menu(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> kit::Dropdown<Scope> {
    let (choices, group) = root.app.library.scope_choices(&root.app.campaigns);
    let scope = root.app.library.view.scope;
    let label = |scope| choices.iter().find(|(choice, ..)| *choice == scope);
    // Without a campaign, what it can use is every source.
    let (chosen, label, _) = label(scope)
        .or_else(|| label(Scope::All))
        .expect("every source");
    let (chosen, label) = (*chosen, label.clone());
    let choices = choices.into_iter().map(|(scope, label, count)| {
        let count = count.map(crate::design::grouped_number);
        let count = count.map(|count| format!(" ({count})"));
        (scope, label + &count.unwrap_or_default())
    });
    let name = "What the Library shows";
    kit::Dropdown::keyed("library-scope", name, choices, Some(chosen))
        .group_at(group)
        .trigger_label(chosen, label)
        .small()
        .on_select(kit::on_edit(cx, |root, scope: &Scope| {
            root.app.library.choose_scope(*scope)
        }))
}

/// The count of a section: its matches during a search, else all its entries.
fn shown_count(library: &Library, section: Section) -> usize {
    let matches = library.found().and_then(|found| found.in_kind(section));
    matches.unwrap_or_else(|| library.count(section))
}

/// A row of the sections. `mark` goes before its words.
fn section_row(
    id: impl Into<ElementId>,
    label: SharedString,
    count: Option<usize>,
    selected: bool,
    mark: Option<(&'static str, gpui::Hsla)>,
) -> kit::Row {
    let c = colors();
    // Only a search shows a section with none.
    let strength = match count {
        Some(0) if label != Section::All.label() => kit::button::DISABLED_OPACITY,
        _ => 1.0,
    };
    let count = count.filter(|&count| count > 0);
    let count = count.map(|count| crate::design::count(count, "", ""));
    let ty = if selected { Type::Strong } else { Type::Body };
    let name = match (&count, mark) {
        (Some(count), _) if label == Section::All.label() => format!("{label} {count}").into(),
        (_, Some((icon, _))) => format!("{icon} {label}").into(),
        _ => label.clone(),
    };
    kit::Row::new(id.into(), name)
        .height(Density::Read.row())
        .selected(selected)
        .children(mark.map(|(icon, tone)| kit::icon(icon, ty, tone).mr(XS)))
        .child(
            kit::text::one_line(ty, if selected { c.text } else { c.muted }, label.clone())
                .flex_1()
                .min_w_0()
                .opacity(strength),
        )
        .children(
            count
                .filter(|_| label != Section::All.label())
                .map(|count| {
                    kit::target(
                        kit::secondary_text(count.clone())
                            .flex_none()
                            .opacity(strength),
                        count.clone(),
                    )
                }),
        )
}

/// The sections of a page that has no room for their column. `count` stands after the chosen one.
fn section_menu(
    root: &SplatRoot,
    count: Option<usize>,
    focus: &FocusHandle,
    cx: &mut Context<SplatRoot>,
) -> Option<impl IntoElement + use<>> {
    let library = &root.app.library;
    let about = about(library).map(|(label, mark)| {
        let mark = mark.map(|(icon, _)| format!("{icon} ")).unwrap_or_default();
        (None, mark + &label)
    });
    let sections = Section::GROUPS.iter().flat_map(|(_, sections)| *sections);
    let sections = sections.filter(|section| library.count(**section) > 0);
    let sections = sections.map(|&section| {
        let label = section.label();
        let label = match library.view.searching() {
            true => {
                let count = crate::design::grouped_number(shown_count(library, section));
                format!("{label} {count}")
            }
            false => label.to_owned(),
        };
        (Some(section), label)
    });
    let choices: Vec<_> = about.into_iter().chain(sections).collect();
    if choices.is_empty() {
        return None;
    }
    let chosen = (!library.about_open()).then_some(library.view.section);
    let menu = kit::Dropdown::keyed(SECTION_MENU, "Section", choices, Some(chosen))
        .placeholder("Section")
        .track(focus)
        .small()
        .one_line();
    let menu = match (chosen, count) {
        (Some(section), Some(count)) => {
            let count = crate::design::grouped_number(count);
            menu.trigger_label(chosen, format!("{} {count}", section.label()))
        }
        _ => menu,
    };
    let choose = kit::on_edit(cx, |root, section: &Option<Section>| match section {
        Some(section) => root.app.library.choose_section(*section),
        None => {
            root.app.library.open_about();
        }
    });
    Some(div().flex_1().min_w_0().child(menu.on_select(choose)))
}

/// The details of the package that the list shows, and the mark of their fault.
fn about(library: &Library) -> Option<(String, Option<(&'static str, gpui::Hsla)>)> {
    let (at, loaded) = (library.about()?, library.loaded.as_ref()?);
    let (note, c) = (&loaded.notes[at], colors().result);
    let mark = match &note.error {
        Some(_) if !note.manifest_gone() => Some((icons::ERROR, c.error)),
        None if !loaded.has_problem(at) => None,
        _ => Some((icons::WARN, c.warning)),
    };
    Some((format!("About {}", note.owner.source()), mark))
}

pub(super) fn sections_column(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let menu = section_focus(window, cx);
    if kit::menu::is_open(&SECTION_MENU.into(), window, cx) {
        kit::menu::close_open_popup(window, cx);
        window.focus(&menu, cx);
    }
    keep_keyboard(
        &menu,
        &root.pages.library.sections.focus_handle(cx),
        window,
        cx,
    );
    let sections = sections_list(root, window, cx);
    kit::scroll_column("library-sections", sections).into_any_element()
}

/// The keyboard place of the `Section` menu.
fn section_focus(window: &mut Window, cx: &mut App) -> FocusHandle {
    kit::focus::own_handle(&SECTION_MENU.into(), window, cx)
}

/// The sections are a list or a menu, as the page has room. The one that shows now takes the
/// keyboard from the other.
fn keep_keyboard(gone: &FocusHandle, shown: &FocusHandle, window: &mut Window, cx: &mut App) {
    if gone.is_focused(window) {
        window.focus(shown, cx);
    }
}

/// The sections that hold entries, and the package details as the row without a section.
fn sections_list(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    type Stop = (SharedString, Option<Section>);
    let library = &root.app.library;
    let about_open = library.about_open();
    let mut rows: Vec<(Option<Stop>, bool, AnyRow)> = Vec::new();
    enum AnyRow {
        Row(Box<kit::Row>),
        Heading(AnyElement),
    }
    if let Some((label, mark)) = about(library) {
        let unsaved = library.about().is_some_and(|at| library.unsaved(at));
        let row = section_row("library-about", label.into(), None, about_open, mark);
        let row = AnyRow::Row(row.unsaved(unsaved).into());
        rows.push((Some(("about".into(), None)), about_open, row));
    }
    for (group_at, (title, sections)) in Section::GROUPS.iter().enumerate() {
        let listed = sections.iter().copied();
        let listed: Vec<_> = listed.filter(|&kind| library.count(kind) > 0).collect();
        if listed.is_empty() {
            continue;
        }
        if !title.is_empty() {
            let heading = kit::group_heading(title, 0, false).into_any_element();
            rows.push((None, false, AnyRow::Heading(heading)));
        }
        for (row_at, section) in listed.into_iter().enumerate() {
            let selected = !about_open && library.view.section == section;
            let id = ElementId::Name(format!("library-section-{group_at}-{row_at}").into());
            let count = shown_count(library, section);
            let row = section_row(id, section.label().into(), Some(count), selected, None);
            let stop = (format!("{section:?}").into(), Some(section));
            rows.push((Some(stop), selected, AnyRow::Row(row.into())));
        }
    }
    let ids = rows
        .iter()
        .map(|(stop, ..)| stop.as_ref().map(|(id, _)| id.clone()));
    let index = Rc::new(kit::RowIndex::new(ids));
    let open = rows.iter().find(|(_, selected, _)| *selected);
    let open = open.and_then(|(stop, ..)| Some(stop.as_ref()?.0.clone()));
    let stops: Vec<Option<Option<Section>>> = rows
        .iter()
        .map(|(stop, ..)| stop.as_ref().map(|(_, stop)| *stop))
        .collect();
    let keys = kit::Keys::new(
        stops.len(),
        stops.len(),
        |root: &mut SplatRoot| &mut root.pages.library.sections,
        move |_| Rc::clone(&index),
        move |root: &mut SplatRoot, row, _, cx| {
            cx.notify();
            match stops.get(row) {
                Some(Some(None)) => root.app.library.open_about(),
                Some(Some(Some(section))) => {
                    root.app.library.choose_section(*section);
                    true
                }
                _ => false,
            }
        },
    )
    .start_at(open);
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(at, (.., row))| match row {
            AnyRow::Row(row) => row.bind(&keys, at, cx.weak_entity()).into(),
            AnyRow::Heading(heading) => kit::list::Item::heading(heading),
        });
    let rows = rows.collect();
    keys.column("library-sections-keys", "Sections", root, rows, window, cx)
}

/// A hidden menu may cover words on hover, but never a file clue or the
/// last digit of a value. A match can move as it is cut, unlike plain facts.
fn words_at_edge(entry: &EntryRow, clear: Pixels, window: &Window) -> bool {
    let line = &entry.line;
    if !line.source.is_empty() || line.folder.is_some() || entry.name.contains(char::is_numeric) {
        return false;
    }
    let Some(last) = line
        .parts
        .iter()
        .rposition(|part| part.contains(char::is_numeric))
    else {
        return line.mark.is_none();
    };
    line.mark.is_none()
        && entry.excerpt.is_none()
        && kit::measure::width(window, Type::Small, &line.parts[..=last].join(" · ")) <= clear
}

/// Keep each warning ahead of the facts. A search hit only replaces facts on a sound entry.
fn detail_line(entry: &EntryRow, rest: &str, color: gpui::Hsla) -> Div {
    if let Some(mark) = &entry.line.mark {
        let parts = mark
            .split(" · ")
            .chain(entry.line.parts.iter().map(String::as_str))
            .collect::<Vec<_>>();
        kit::text::fact_line(Type::Small, color, &parts)
    } else if let Some(hit) = &entry.excerpt {
        let label = entry
            .line
            .parts
            .first()
            .map_or(0, |part| part.len() + " · ".len());
        let start = if label <= hit.start { label } else { 0 };
        let (label, words) = rest.split_at(start);
        kit::text::match_line(
            Type::Small,
            color,
            label,
            words,
            hit.start - start..hit.end - start,
        )
    } else if entry.line.parts.len() == 1 {
        // A file error has one cause. The list already drew its icon.
        kit::text::fact_line(Type::Small, color, &[rest])
    } else {
        kit::text::fact_line(Type::Small, color, &entry.line.parts)
    }
}

/// Keep the distinguishing folder and file. Use the space before them for the source,
/// and what remains for the facts.
fn subtitle(entry: &EntryRow) -> Div {
    let line = &entry.line;
    kit::list::detail(&line.marked(&line.facts()), |rest, color| {
        let mut source = line.source.clone();
        if line.folder.is_some() && (!rest.is_empty() || !source.is_empty()) {
            source.push_str(" · ");
        }
        let facts = detail_line(entry, rest, color);
        let source = kit::text::one_line(Type::Small, color, source);
        let words = kit::flex_row()
            .min_w_0()
            .child(facts.min_w_0())
            .child(source.flex_none().max_w_full());
        let Some(folder) = &line.folder else {
            return words.flex_1();
        };
        let end = kit::text::file_hint(color, folder, "", None);
        kit::flex_row()
            .flex_1()
            .min_w_0()
            .child(words)
            .child(end.flex_none().max_w_full())
    })
}

/// A name in a table, its fault, and what tells it from another entry of its name. Beside a folder
/// the name keeps at least half of the width.
fn named(title: Div, mark: Option<impl IntoElement>, entry: &EntryRow) -> Div {
    let line = &entry.line;
    let folder = line.folder.as_ref().filter(|_| line.shared);
    let source = line.source.trim_start_matches(" · ");
    let sourced = line.needs_source || (line.shared && folder.is_none());
    let mut words = line.marked(if sourced { source } else { "" });
    let has_detail = folder.is_some() || !words.is_empty();
    // Without any values, keep the kind from the second line after any warning or source.
    if entry.cells.iter().all(Option::is_none) {
        if !words.is_empty() {
            words.push_str(" · ");
        }
        words.push_str(&line.facts());
    }
    let beside = (!words.is_empty()).then(|| {
        // The table puts its facts in separate cells. Keep only the detail
        // assembled above, including the source that distinguishes namesakes.
        let detail = kit::list::detail(&words, |rest, color| {
            let parts = rest.split(" · ").collect::<Vec<_>>();
            kit::text::fact_line(Type::Small, color, &parts)
        });
        if has_detail {
            detail.flex_1()
        } else {
            detail.flex_none()
        }
    });
    let source_beside_folder = folder.is_some() && sourced && !source.is_empty();
    let title = title.when(
        (folder.is_none() && has_detail) || source_beside_folder,
        |title| title.flex_none().max_w(relative(0.7)),
    );
    // A lone kind belongs to the name. Keep the wider gap for a source or a warning.
    let gap = if !has_detail && beside.is_some() && mark.is_none() {
        XS
    } else {
        S
    };
    let name = kit::h_flex().gap(gap).child(title).children(mark);
    let name = name
        .children(beside)
        .when(source_beside_folder, |name| name.flex_1());
    let Some(folder) = folder else { return name };
    kit::text::file_hint(colors().muted, folder, "", Some(name))
}

/// How the rows of one kind show its facts.
struct Columns {
    sort: Sort,
    facts: Vec<(Fact, Pixels)>,
    /// One line, with a column for each fact. Else the facts are the second line of the row.
    table: bool,
    saved_ac: bool,
}

impl Columns {
    /// The last heading can run over the row menu and scroll bar. Its values stay clear of both.
    fn heading_extra() -> Pixels {
        S + kit::IconButton::SIZE + SCROLL_BAR_WIDTH
    }

    fn label(fact: Fact, saved_ac: bool) -> &'static str {
        if saved_ac && fact == Fact::Armor {
            "Saved AC"
        } else {
            fact.label()
        }
    }

    fn button(by: Option<Fact>, sort: Sort, saved_ac: bool) -> kit::Button {
        let label = by.map_or("Name", |fact| Self::label(fact, saved_ac));
        let sorted = sort.by == by;
        let act = if sorted {
            "Reverse the order of"
        } else {
            "Sort by"
        };
        let id = ElementId::Name(format!("library-sort-{label}").into());
        let button = kit::Button::quiet(id, label)
            .small()
            .compact()
            .density(Density::Read)
            .name(format!("{act} {label}"));
        match sort.down {
            _ if !sorted => button,
            true => button.icon_after(icons::MOVE_DOWN),
            false => button.icon_after(icons::MOVE_UP),
        }
    }

    fn new(root: &SplatRoot, gutters: Pixels, width: Pixels, window: &Window) -> Self {
        let library = &root.app.library;
        let saved_ac = root.pages.party.has_fighters();
        let (all, sort) = (library.view.columns(), library.sort());
        let words = |words| kit::measure::width(window, Type::Small, words);
        let arrow = XS + kit::measure::icon_width(window, Type::Body, icons::MOVE_UP);
        let width = width - gutters;
        let button = |by| Self::button(by, sort, saved_ac).width(window);
        // Item names often end in a price or a bonus.
        let name = match library.view.section {
            Section::Items => px(192.0),
            // Leave room for the full Max HP heading beside the five usual facts.
            Section::Creatures => px(112.0),
            _ => px(136.0),
        };
        let fit = |table: bool| {
            let column = |fact: Fact| {
                if !table {
                    return button(Some(fact));
                }
                let mut heading = words(Self::label(fact, saved_ac)) + XS;
                if sort.by == Some(fact) {
                    heading += arrow;
                }
                if all.last() == Some(&fact) {
                    heading -= Self::heading_extra();
                }
                let pad = if fact.is_number() { XS } else { px(0.) };
                heading.max(words(fact.widest()) + pad)
            };
            // Compact headings can use the space above the row menu and bar.
            // The first button hangs its left padding in the gutter.
            let mut room = if table {
                kit::KeyList::menu_row_width(width) - S * 2.0 - name
            } else {
                width - S - FOCUS_WIDTH - (button(None) - XS)
            };
            // The compact row uses the same first facts, including the active sort.
            // Put the others in More sorts until the table can show their values.
            let count = if table { all.len() } else { facts::IN_LINE };
            let kept: Vec<_> = facts::kept(all, sort.by)
                .take(count)
                .enumerate()
                .take_while(|(i, fact)| {
                    room -= column(*fact) + S;
                    // The table has room beside Name. In a compact list, the
                    // final heading can replace the menu when all sorts fit.
                    if table || *i + 1 == all.len() {
                        room >= Pixels::ZERO
                    } else {
                        room >= XS + kit::IconButton::SIZE
                    }
                })
                .map(|(_, fact)| fact)
                .collect();
            let shown = all.iter().copied().filter(|fact| kept.contains(fact));
            let mut columns: Vec<_> = shown.map(|fact| (fact, column(fact))).collect();
            // Once every column fits, let a list of values use the room beyond a long
            // name. Keep one width for the heading and every visible row.
            if table
                && kept.len() == all.len()
                && let Some((Fact::Of(Facet::Habitat | Facet::SpellClass), width)) =
                    columns.last_mut()
            {
                *width += (room + name - px(300.)).max(Pixels::ZERO);
            }
            columns
        };
        // A table shows each fact that a line does, so a wider list never shows fewer.
        let columns = fit(true);
        let table = !all.is_empty() && columns.len() >= all.len().min(facts::IN_LINE);
        let facts = if table { columns } else { fit(false) };
        Self {
            sort,
            facts,
            table,
            saved_ac,
        }
    }

    fn row_height(&self, compact: bool) -> Pixels {
        if self.table {
            return Density::Read.row();
        }
        let gap = if compact { XS } else { S };
        Type::Body.line_px() + Type::Small.line_px() + gap
    }

    /// The names of the columns. A press sorts the list, and one more turns it around.
    fn headings(&self, all: &[Fact], cx: &mut Context<SplatRoot>) -> Div {
        let heading = |by: Option<Fact>| {
            Self::button(by, self.sort, self.saved_ac)
                .on_click(kit::clicked(cx, move |root| root.app.library.sort_by(by)))
        };
        let name = heading(None);
        let facts = self.facts.iter().map(|&(fact, _)| heading(Some(fact)));
        let more = (all.len() > self.facts.len()).then(|| {
            let trigger = kit::IconButton::overflow("library-more-sorts", "More sorts");
            let mut menu = kit::MenuButton::new("library-sort-menu", trigger);
            for &fact in all {
                if !self.facts.iter().any(|&(shown, _)| shown == fact) {
                    menu = menu.item(heading(Some(fact)).into());
                }
            }
            menu
        });
        if !self.table {
            return kit::h_flex()
                .pl(S)
                .pr(FOCUS_WIDTH)
                .gap(XS)
                .child(kit::button::line([name].into_iter().chain(facts)))
                .children(more);
        }
        let name = kit::button::flush_line([name]).gap(S).children(more);
        let facts = facts.zip(&self.facts).map(|(button, &(fact, width))| {
            let last = self.facts.last().is_some_and(|&(end, _)| end == fact);
            let width = if last {
                width + Self::heading_extra()
            } else {
                width
            };
            let cell = div().flex().flex_none().w(width);
            match fact.is_number() {
                true => cell.justify_end().child(button),
                false => cell.child(kit::button::flush_line([button])),
            }
        });
        kit::h_flex()
            .gap(S)
            .pl(FOCUS_WIDTH + S)
            .pr(FOCUS_WIDTH)
            .child(self.name(name))
            .children(facts)
    }

    fn name(&self, name: impl IntoElement) -> Div {
        // Keep the facts near even a short name in a wide list.
        div().flex_1().min_w_0().max_w(px(320.)).child(name)
    }

    fn cells(&self, entry: &EntryRow) -> Vec<Div> {
        let c = colors();
        let columns = self.facts.iter().filter(|_| self.table).zip(&entry.cells);
        columns
            .map(|(&(fact, width), words)| {
                let words = words.as_deref().unwrap_or_else(|| fact.empty_cell());
                kit::text::one_line(Type::Small, c.muted, words.to_owned())
                    .w(width)
                    .flex_none()
                    .when(fact.is_number(), |cell| cell.text_right().pr(XS))
            })
            .collect()
    }
}

const SEARCH: &str = "library-search";

fn search_field(
    root: &SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let field = kit::TextField::search_for(
        SEARCH,
        root.app.library.view.search.clone(),
        "Search the Library",
        SEARCH_HINT,
        cx,
        |root, words| {
            root.pages.library.find_after_open = None;
            root.app.library.set_search(words);
        },
    )
    .tight()
    .focus(focus)
    .clearable("library-search-clear", "Clear");
    let find = cx.listener(|root, _: &kit::find::Find, window, cx| {
        let asked = root.pages.library.find_after_open.take();
        if asked.is_some() && asked == super::reading(root) && !root.modal_open(window, cx) {
            root.pages.library.find.open(window, cx);
            cx.notify();
        } else {
            cx.propagate();
        }
    });
    keys.field(field, cx).on_action(find)
}

fn empty_list(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let library = &root.app.library;
    let scope = library.view.scope;
    if library.total() == 0 && !library.view.searching() && scope != Scope::Uses {
        let title = match scope {
            Scope::Package(id) => {
                let package = root.app.campaigns.registered_module(id);
                let name = package.map_or("this package", |package| &package.name);
                format!("No entries in {name} yet")
            }
            _ => "No entries of your own yet".to_owned(),
        };
        if library.form == Form::Entry {
            return kit::empty::beside_form(icons::LIBRARY, title).into_any_element();
        }
        let new = kit::Button::primary("library-empty-new", "New entry")
            .opens_form()
            .icon(icons::ADD)
            .on_click(kit::clicked(cx, |root| root.app.library.open_new_entry()));
        let help = "Create the first entry, or copy one from another source.";
        return kit::empty_state(icons::LIBRARY, title, help, Some(new)).into_any_element();
    }
    let words = library.empty_words(&root.app.campaigns);
    let line = kit::v_flex().items_start().pl(S);
    if library.view.searching() {
        let none = kit::NoMatches::new(SEARCH, "entries", &library.view.search);
        let none = none.line(words).link(hidden(root, cx));
        return line.child(none).into_any_element();
    }
    line.child(kit::text(Type::Body, colors().muted, words))
        .children(hidden(root, cx))
        .into_any_element()
}

fn hidden(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<kit::Link> {
    let words = root.app.library.hidden_words()?;
    let show = kit::Link::new("library-show-hidden", words).hint("Show them, with the same words");
    Some(show.on_click(kit::clicked(cx, |root| root.app.library.show_hidden())))
}

fn gutters(compact: bool) -> Pixels {
    kit::ListDetail::LIST_GUTTER * if compact { 1.0 } else { 2.0 }
}

/// Leave room for CR, AC, Max HP, creature type and a pair of sizes when possible.
pub(super) fn preferred_width(compact: bool) -> Pixels {
    px(284.) + S * 2. + FOCUS_WIDTH * 2. + SCROLL_BAR_WIDTH + gutters(compact)
}

pub(super) fn entries_column(
    root: &mut SplatRoot,
    index: Option<&Arc<ContentIndex>>,
    compact: bool,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.library.take_entered() {
        find_after_open(root, window);
    }
    let columns = Columns::new(root, gutters(compact), width, window);
    let found = root.app.library.found();
    let (count, entries) = found.map_or((0, 0), |found| (found.len(), found.entries()));
    let reveal = root.app.library.take_reveal();
    let keys = entry_keys(root, count, reveal.as_ref());
    let to_list = std::mem::take(&mut root.pages.library.to_list);
    let to_search = to_list && root.app.library.selected_row().is_none();
    if to_list && !to_search {
        root.pages.library.keys.focus(window, cx);
    }
    let search = search_field(root, &keys, to_search, cx);
    let library = &root.app.library;
    let (view, filter) = (&library.view, library.view.filter());
    let (facts, searching) = (view.facts(), library.searching_bodies());
    let title = match view.section {
        _ if view.searching() => Some("Results"),
        _ if !filter.is_empty() => Some("Matches"),
        Section::All => None,
        section => (compact || facts.is_none()).then(|| section.label()),
    };
    let counted = title.filter(|_| !searching);
    let more = hidden(root, cx).filter(|_| count > 0);
    let more = more.map(|more| more.small().cut());
    // One line at each width, so that a side panel does not move the first entry. A narrow list has
    // the sections in it, and the rest under the entries.
    let mut heading = kit::flex_row().flex_1().min_w_0().items_center().gap(S);
    let mut foot = None;
    if compact {
        let focus = section_focus(window, cx);
        keep_keyboard(
            &root.pages.library.sections.focus_handle(cx),
            &focus,
            window,
            cx,
        );
        heading = heading.children(section_menu(root, counted.map(|_| entries), &focus, cx));
        foot = match searching {
            true => Some(kit::searching().into_any_element()),
            false => more.map(IntoElement::into_any_element),
        };
    } else if searching {
        heading = heading.child(kit::searching());
    } else {
        let title = title.map(|title| kit::text::group_label(title, entries).flex_none());
        heading = heading.children(title).children(more);
    }
    let heading = if let Some((facts, what)) = facts {
        let help = "Counts include all entries in the selected sources.";
        let bar = kit::FilterBar::new(
            "library-filter",
            &filter,
            || library.filter_choices(),
            window,
            cx,
        );
        let bar = bar
            .counts_help(help)
            .facts(facts)
            .entries(what)
            .on_change(kit::on_edit(cx, |root, filter: &Filter| {
                root.app.library.set_filter(filter.clone());
            }));
        bar.beside(heading).into_any_element()
    } else {
        let line = kit::flex_row().min_h(Density::Scan.control());
        line.items_center().child(heading).into_any_element()
    };
    let words = |words: String| kit::text::one_line(Type::Small, colors().muted, words);
    let outside = library.outside_label();
    let mut column = kit::v_flex()
        .size_full()
        .child(search)
        .children(outside.map(|name| words(format!("Outside these results: {name}"))))
        .child(div().pt(XS).child(heading))
        .children(library.close_names().map(|close| words(close.to_owned())));
    if count == 0 && !searching {
        column = column
            .when(title.is_none(), |column| column.child(kit::gap(S)))
            .child(empty_list(root, cx));
    }
    let all = root.app.library.view.columns();
    if !all.is_empty() && count > 0 {
        column = column.child(columns.headings(all, cx));
    }
    let handle = root.pages.library.keys.scroll().clone();
    let library = &root.app.library;
    let key = kit::PlaceKey::new("library-entries", root.app.campaigns.active_id())
        .view(&library.query());
    match &reveal {
        Some(Reveal::Place(Some(place))) => root.pages.lists.restore(*place),
        Some(Reveal::Start | Reveal::Top) => root.pages.lists.forget(&key),
        _ => {}
    }
    // A side panel can fold the sections column without moving the rows.
    let full = root.work_width(window, cx) - M * 2.;
    let height = columns.row_height(full < px(super::SECTIONS_WIDTH));
    let scroller = kit::list_place::Rows(&handle, height);
    root.pages.lists.keep(&key, &scroller, count, |row| {
        let found = library.found()?;
        if let Some(words) = found.heading(row) {
            return Some(kit::RowKey::of(&words));
        }
        let note = &library.loaded.as_ref()?.notes[found.note(row)?];
        Some(kit::RowKey::of(&note.file()))
    });
    let selected = library.selected_row();
    let place = root.pages.lists.place(&key);
    root.app.library.set_list_place(place);
    match (reveal, selected) {
        (Some(Reveal::Row), Some(row)) => handle.scroll_to_item(row, ScrollStrategy::Center),
        (Some(Reveal::Place(_)), Some(row)) => handle.scroll_to_item(row, ScrollStrategy::Nearest),
        _ => {}
    }
    let index = index.cloned();
    let row_keys = keys.clone();
    let clear = kit::KeyList::menu_row_width(width - gutters(compact)) - S * 2.;
    let rows = kit::virtual_list::visible_rows(cx, move |root, row, window, cx| {
        let library = &root.app.library;
        if let Some(words) = library.found()?.heading(row) {
            let heading = kit::text::group_label(words, 0).items_end();
            return Some(kit::list::Item::heading(heading.h(height).px(S).pb(XS)));
        }
        let facts: Vec<_> = columns.facts.iter().map(|(fact, _)| *fact).collect();
        let entry = library.entry_row_with_armor(row, index.as_deref(), &facts, |note| {
            crate::gui::pages::party::member_armor(root, note)
        })?;
        let (at, open) = (entry.at, library.selected() == Some(entry.at));
        let name = SharedString::from(&entry.name);
        let ghost = |file| (file, kit::drag::Ghost::new(icons::LIBRARY, name.clone()));
        let id = |part| ElementId::Name(format!("library-{part}-{at}").into());
        let words = format!("{name} · {}", entry.line.whole());
        let title = kit::list::title(name.clone(), open, &[]);
        let unsaved = library.unsaved(at);
        let content = if columns.table {
            let mark = unsaved.then(|| kit::unsaved_mark(id("unsaved")));
            columns.name(named(title, mark, &entry))
        } else {
            kit::list::two_lines(title, subtitle(&entry))
        };
        let only_words = !columns.table && words_at_edge(&entry, clear, window);
        let line = kit::Row::new(id("row"), words)
            .bind(&row_keys, row, cx.weak_entity())
            .height(height)
            .selected(open)
            .unsaved(unsaved && !columns.table)
            .only_words(only_words)
            .child(content)
            .children(columns.cells(&entry))
            .drags(entry.file.map(ghost));
        let place = div().id(id("entry")).w_full().with_tooltip(entry.hover);
        Some(line.wrap(move |line| place.child(line)))
    });
    let rows = keys.fill("library-entries", "Entries", root, rows, cx);
    root.pages.library.entry_keys = Some(keys);
    let list = div().min_h_0().pt(XS).child(rows);
    let list = match &foot {
        // The foot stands directly under the last entry of a short list.
        Some(_) => list.h(XS + kit::KeyList::height_for_rows(height, count)),
        None => list.flex_1(),
    };
    column
        .child(list)
        .children(foot.map(|foot| div().flex_none().pt(XS).pl(S).child(foot)))
        .into_any_element()
}

struct EntryIds(Option<Rows>);

impl kit::RowIds<SplatRoot> for EntryIds {
    fn id(&self, row: usize) -> Option<SharedString> {
        self.0.as_ref()?.id(row).map(SharedString::from)
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.0.as_ref()?.row_of(id)
    }

    fn gone(&self, id: &str) -> bool {
        let rows = self.0.as_ref();
        rows.is_some_and(|rows| rows.note_of(id).is_none())
    }
}

/// After a press from the search field, Ctrl+F there finds in the entry that opened.
fn find_after_open(root: &mut SplatRoot, window: &Window) {
    let pressed = !root.app.library.dirty() && !root.pages.library.keys.focused(window);
    root.pages.library.find_after_open = pressed.then(|| super::reading(root)).flatten();
}

/// The list shows a row for the DM (`reveal`): that row is active then.
fn entry_keys(root: &mut SplatRoot, count: usize, reveal: Option<&Reveal>) -> kit::Keys<SplatRoot> {
    let library = &root.app.library;
    let asked = Some((library.query(), library.searching_bodies()));
    let old = std::mem::replace(&mut root.pages.library.query, asked.clone());
    let answered = old != asked;
    let changed = old.map(|old| old.0) != asked.map(|asked| asked.0);
    if changed || reveal.is_some() {
        root.pages.library.keys.reset();
    }
    let lead = library.leading_row().filter(|row| *row < count);
    let open = library.selected_row();
    // A click and a paused arrow both use the rows drawn for this handler. The file that they name
    // is looked up in the current load.
    let ids = Rc::new(EntryIds(library.rows()));
    let (shown, index) = (ids.clone(), ids.clone());
    let keys = kit::Keys::new(
        count,
        10,
        |root: &mut SplatRoot| &mut root.pages.library.keys,
        move |_| index.clone(),
        move |root: &mut SplatRoot, row, window, cx| {
            let library = &root.app.library;
            // The row that the DM saw, also when another answer came after it.
            let pressed = shown.0.as_ref().and_then(|rows| rows.id(row));
            let note = pressed.and_then(|id| library.rows()?.note_of(&id));
            let Some(at) = note else {
                return false;
            };
            let taken = root.app.press_library_entry(at);
            find_after_open(root, window);
            cx.notify();
            taken
        },
    )
    .keeps_enter(|root: &mut SplatRoot| root.app.keep_library_enter())
    .start_at(
        ids.0
            .as_ref()
            .and_then(|rows| rows.note_id(library.selected()?)),
    )
    .with_reader(library.form == Form::Closed, |root| {
        let library = &mut root.app.library;
        let rows = library.found().map_or(0, |found| found.len());
        // A pause opens only what the list can open by itself.
        let active = root.pages.library.keys.active(rows);
        if library.waits_for_enter(active).is_some() {
            return false;
        }
        if library.dirty() {
            library
                .acts
                .refuse("Kept the entry open because it had unsaved changes.");
            return false;
        }
        true
    })
    .commands(entry_commands);
    // The leading row is active until the DM moves to another one.
    let active = keys.active(root);
    let leads = active.is_none() || root.pages.library.keys.suggested();
    if reveal == Some(&Reveal::Start) && count > 0 {
        keys.track_active(root, 0);
    } else if reveal.is_some()
        && let Some(row) = open
    {
        keys.track_active(root, row);
    } else if changed || leads && (answered || active != lead) {
        keys.suggest(root, lead, answered);
    }
    keys
}

fn entry_commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let library = &root.app.library;
    let Some(at) = library.rows().and_then(|rows| rows.note_of(id)) else {
        return Vec::new();
    };
    let link = library
        .note_file(at)
        .and_then(|file| copy_link(root, id, &file));
    super::acts::commands(
        root,
        at,
        link.unwrap_or_else(kit::RowCommand::unavailable_link),
    )
}

fn copy_link(root: &SplatRoot, id: &str, file: &EntryFile) -> Option<kit::RowCommand<SplatRoot>> {
    use splat_note_editor::LinkContext::Prose;
    let index = root.ctx.get(crate::requests::LINK_INDEX)?;
    let at = index.at_entry_file(file).ok()?;
    let link = crate::gui::links::written_link(&index, at, None, Prose).ok()?;
    let (owner, link) = (SharedString::from(id.to_owned()), link.text().to_owned());
    Some(kit::RowCommand::copy(
        owner,
        link,
        |root: &mut SplatRoot| &mut root.pages.library.keys,
    ))
}
