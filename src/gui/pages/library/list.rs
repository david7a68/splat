//! The Library's list: the scope drop-down, the sections column, the search and the entry rows
//! (a virtual list: only the rows in view draw), and the empty campaign scope.
use super::{footer, forms};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Density, L, S, SCROLL_BAR_WIDTH, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::model::{EmptyList, ListHeading, ListMove, ListView, Section, SectionRow};
use crate::lookup::ContentIndex;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, ScrollStrategy, SharedString,
    Styled, Window, div, prelude::*, px,
};
use std::sync::Arc;

pub(super) const SEARCH_HINT: &str = "Search the Library…";

/// The scope drop-down (`Library::scope_menu`): what the catalogue shows. Choosing here never
/// changes the active campaign.
fn scope_menu(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    use crate::library::{Scope, scope_name};
    let (choices, chosen, group) = root.app.library.scope_choices(&root.app.campaigns);
    kit::Dropdown::keyed(
        "library-scope",
        "What the Library shows",
        choices,
        Some(chosen),
    )
    .group_at(group)
    .trigger_label(Scope::Uses, scope_name(&root.app.campaigns, Scope::Uses))
    .trigger_label(
        Scope::Campaign,
        scope_name(&root.app.campaigns, Scope::Campaign),
    )
    .one_line()
    .on_select(kit::on_edit(cx, |root, scope: &crate::library::Scope| {
        root.app.library.choose_scope(*scope)
    }))
}

/// The header already shows the total for a group with only one row. All entries keeps
/// the page total in its accessible name.
fn section_row(id: ElementId, row: &SectionRow, show_count: bool) -> kit::Row {
    let c = colors();
    let name = if row.section == Section::All {
        let count = crate::design::count(row.count, "", "");
        SharedString::from(format!("{} {count}", row.label))
    } else {
        row.label.into()
    };
    kit::Row::new(id, name)
        .height(Density::Read.row())
        .selected(row.selected)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .ty(if row.selected {
                    Type::Strong
                } else {
                    Type::Body
                })
                .text_color(if row.selected { c.text } else { c.muted })
                .truncate()
                .child(row.label),
        )
        .when(show_count, |item| {
            let count = crate::design::count(row.count, "", "");
            item.child(kit::target(
                kit::secondary_text(count.clone()).flex_none(),
                count,
            ))
        })
}

/// The package's About row.
fn about_row(
    label: String,
    selected: bool,
    unsaved: bool,
    (press, listed): (
        impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
        kit::Listed,
    ),
) -> kit::Row {
    let c = colors();
    // The mark has the fault's tone (`about_label`): an unreadable manifest is an error, a
    // deleted one or another problem a warning, as on an entry row.
    let (mark, words) = [
        (icons::ERROR, c.result.error),
        (icons::WARN, c.result.warning),
    ]
    .into_iter()
    .find_map(|(icon, tone)| {
        label
            .strip_prefix(icon)
            .map(|rest| (Some((icon, tone)), rest.trim_start().to_owned()))
    })
    .unwrap_or((None, label.clone()));
    let ty = if selected { Type::Strong } else { Type::Body };
    kit::Row::new("library-about", label.clone())
        .height(Density::Read.row())
        .selected(selected)
        .unsaved(unsaved)
        .children(mark.map(|(icon, tone)| kit::icon(icon, ty, tone).mr(XS)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .ty(ty)
                .text_color(if selected { c.text } else { c.muted })
                .truncate()
                .child(words),
        )
        .listed(listed)
        .on_click(press)
}

/// The sections column of a wide page.
pub(super) fn sections_column(
    root: &mut SplatRoot,
    list: &ListView,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sections = sections_list(root, list, true, window, cx);
    kit::v_flex()
        .size_full()
        .gap(XS)
        .child(div().pr(SCROLL_BAR_WIDTH).child(scope_menu(root, cx)))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(kit::scroll_column("library-sections", sections)),
        )
        .into_any_element()
}

/// What a row of the sections list opens.
#[derive(Clone, Copy)]
enum SectionStop {
    About(crate::library::NoteAt),
    Section(
        crate::library::model::Section,
        Option<crate::library::model::Section>,
    ),
}

/// The package's About row, then (`groups`: a wide page) the sections by group, as one key list
/// (`kit::Keys`): Up and Down move over the rows (a group's heading is no stop), Enter opens
/// the row as a press does. A section has no command of its own, so its row opens no menu.
fn sections_list(
    root: &mut SplatRoot,
    list: &ListView,
    groups: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    // The rows' ids and what each opens: a few dozen sections (exempt from the scale rules).
    let mut stops: Vec<Option<(SharedString, SectionStop)>> = Vec::new();
    let mut open = None;
    if let Some((note, _, selected)) = &list.about {
        if *selected {
            open = Some(SharedString::from("about"));
        }
        stops.push(Some(("about".into(), SectionStop::About(*note))));
    }
    if groups {
        for group in &list.groups {
            if !group.title.is_empty() {
                stops.push(None);
            }
            for row in &group.rows {
                let id = SharedString::from(format!("{:?}/{:?}", row.section, row.kind));
                if row.selected {
                    open = Some(id.clone());
                }
                stops.push(Some((id, SectionStop::Section(row.section, row.kind))));
            }
        }
    }
    let index = std::rc::Rc::new(kit::RowIndex::new(
        stops
            .iter()
            .map(|stop| stop.as_ref().map(|(id, _)| id.clone())),
    ));
    let stops = std::rc::Rc::new(stops);
    let acted = std::rc::Rc::clone(&stops);
    let keys = kit::Keys::new(
        stops.len(),
        stops.len(),
        |root: &mut SplatRoot| &mut root.pages.library.sections,
        move |root: &mut SplatRoot, row, _, cx| {
            match acted
                .get(row)
                .and_then(|stop| stop.as_ref().map(|(_, stop)| *stop))
            {
                Some(SectionStop::About(note)) => root.app.library.open_about(note),
                Some(SectionStop::Section(section, kind)) => {
                    root.app.library.choose_section(section, kind);
                }
                None => return,
            }
            cx.notify();
        },
    )
    .start_at(open)
    .rows(move |_| std::rc::Rc::clone(&index), |_, _| Vec::new());
    let press = |at: usize| {
        let keys = keys.clone();
        cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            keys.act(root, at, window, cx);
        })
    };
    let mut rows = Vec::new();
    if let Some((note, label, selected)) = &list.about {
        let at = rows.len();
        rows.push(
            about_row(
                label.clone(),
                *selected,
                root.app.library.note_unsaved(*note),
                (press(at), keys.listed()),
            )
            .into_any_element(),
        );
    }
    if groups {
        for (group_at, group) in list.groups.iter().enumerate() {
            if !group.title.is_empty() {
                rows.push(kit::group_heading(group.title, group.count, false).into_any_element());
            }
            for (row_at, row) in group.rows.iter().enumerate() {
                let at = rows.len();
                rows.push(
                    section_row(
                        ElementId::Name(format!("library-section-{group_at}-{row_at}").into()),
                        row,
                        group.rows.len() > 1,
                    )
                    .listed(keys.listed())
                    .on_click(press(at))
                    .into_any_element(),
                );
            }
        }
    }
    let name = if groups { "Sections" } else { "About" };
    keys.column("library-sections-keys", name, root, rows, window, cx)
}

/// A row's second line: a leading warning mark in its tone, then the words.
fn subtitle(words: &str) -> impl IntoElement {
    let c = colors();
    let (mark, rest, color) = if let Some(rest) = words.strip_prefix(icons::ERROR) {
        (
            Some((icons::ERROR, c.result.error)),
            rest.trim_start(),
            c.result.error,
        )
    } else if let Some(rest) = words.strip_prefix(icons::WARN) {
        (
            Some((icons::WARN, c.result.warning)),
            rest.trim_start(),
            c.muted,
        )
    } else {
        (None, words, c.muted)
    };
    let (head, folder) = folder_last(rest);
    kit::h_flex()
        .gap(XS)
        .min_w_0()
        .children(mark.map(|(icon, tone)| kit::icon(icon, Type::Small, tone)))
        .child(
            kit::flex_row()
                .min_w_0()
                .ty(Type::Small)
                .text_color(color)
                .child(div().min_w_0().truncate().child(head.to_owned()))
                .children(folder.map(|folder| {
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .child(folder.to_owned())
                })),
        )
}

/// A row's second line split before the folder that ends it (`Same entry in two files · … ·
/// ashen-marches-copy/`): the folder tells two files apart, so the words before it shorten and
/// the folder stays whole (round 25 FF5). No folder: the whole line.
pub(super) fn folder_last(words: &str) -> (&str, Option<&str>) {
    match words.rfind(" · ") {
        Some(at) if words.ends_with('/') => (&words[..at], Some(&words[at..])),
        _ => (words, None),
    }
}

/// The entries column: a compact page's drop-downs, the search, the heading and the rows.
pub(super) fn entries_column(
    root: &mut SplatRoot,
    list: &ListView,
    index: &Option<Arc<ContentIndex>>,
    compact: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut column = kit::v_flex().size_full();
    if compact {
        let sections = list.section_choices.iter().map(|(section, label)| {
            let words = match section {
                Section::All => "All",
                Section::Characters => "Characters",
                _ => label,
            };
            (*section, words.to_owned())
        });
        // Stack the filters before a section name breaks mid-word beside Lookup.
        let filter = || div().flex_1().min_w(px(136.0));
        column = column.child(
            kit::flex_row()
                .flex_wrap()
                .gap_x(S)
                .gap_y(XS)
                .pb(XS)
                .child(filter().child(scope_menu(root, cx)))
                .when(!list.section_choices.is_empty(), |line| {
                    line.child(
                        filter().child(
                            kit::Dropdown::keyed(
                                "library-section",
                                "Section",
                                sections,
                                list.chosen_section,
                            )
                            .placeholder(if list.searching { "Browse" } else { "Section" })
                            .on_select(kit::on_edit(
                                cx,
                                |root, section: &Section| {
                                    root.app.library.choose_section(*section, None);
                                },
                            )),
                        ),
                    )
                }),
        );
    }
    let search = root.app.library.search_text().to_owned();
    let keys = entry_keys(root, list);
    let field = kit::TextField::search_for(
        "library-search",
        search,
        "Search the Library",
        SEARCH_HINT,
        cx,
        |root, words| {
            root.pages.library.find_after_open = None;
            root.app.library.set_search(words);
        },
    )
    .on_enter(super::act(cx, |root, _, cx| {
        // When no row has the keyboard, Enter accepts the list's preview.
        if let Some(entry) = super::reading(root) {
            root.app.library.use_reader();
            root.pages.library.find_after_open = Some(entry);
            cx.notify();
        }
    }))
    .clearable("library-search-clear", "Clear");
    column = column.child(keys.field(field, cx).on_action(cx.listener(
        |root, _: &kit::find::Find, window, cx| {
            if root
                .pages
                .library
                .find_after_open
                .take()
                .is_some_and(|entry| Some(entry) == super::reading(root))
                && !root.modal_open(window, cx)
            {
                root.pages.library.find.open(window, cx);
                cx.notify();
            } else {
                cx.propagate();
            }
        },
    )));
    if compact && list.about.is_some() {
        column = column.child(sections_list(root, list, false, window, cx));
    }
    // Anchor the filter menu at the start of the list, independent of the result count.
    let mut heading = kit::wrapping_row().gap_x(S).gap_y(XS).pt(XS);
    if let Some((facts, entries)) = list.filter_bar {
        let library = &root.app.library;
        heading = heading.child(
            div().min_w_0().child(
                kit::FilterBar::new(
                    "library-filter",
                    &library.filter(),
                    || library.filter_choices(),
                    window,
                    cx,
                )
                .facts(facts)
                .entries(entries)
                .on_change(kit::on_edit(
                    cx,
                    |root, filter: &splat_content::content::creature_filter::Filter| {
                        root.app.library.set_filter(filter.clone());
                    },
                )),
            ),
        );
    }
    if let Some(label) = list.heading {
        heading = heading.child(match label {
            ListHeading::Searching => kit::searching(),
            ListHeading::Count(title) => kit::label(title, list.rows).flex_none(),
        });
    }
    column = column.child(heading);
    if list.close_names {
        column = column.child(kit::text(
            Type::Body,
            c.muted,
            crate::library::model::CLOSE_NAMES,
        ));
    }
    if let Some(empty) = &list.empty {
        if list.heading.is_none() {
            column = column.child(kit::gap(S));
        }
        column = column.child(match empty {
            EmptyList::Package { name, form: true } => kit::v_flex()
                .gap(S)
                .child(kit::icon(icons::LIBRARY, Type::Title, c.muted))
                .child(kit::text(
                    Type::Title,
                    c.text,
                    format!("No entries in {name} yet"),
                ))
                .into_any_element(),
            EmptyList::Package { name, form: false } => kit::empty_state(
                icons::LIBRARY,
                format!("No entries in {name} yet"),
                "Create the first entry.",
                Some(
                    kit::Button::primary("library-empty-new", "New entry")
                        .opens_form()
                        .icon(icons::ADD)
                        .on_click(kit::clicked(cx, |root| {
                            root.app.library.start_package_entry();
                        })),
                ),
            )
            .into_any_element(),
            EmptyList::Words { words, wider } => kit::v_flex()
                .items_start()
                .pl(S)
                .child(kit::text(Type::Body, c.muted, words.clone()))
                .when(*wider, |block| {
                    block.child(
                        kit::Button::quiet(
                            "library-search-everything",
                            crate::library::SEARCH_EVERYTHING,
                        )
                        .density(Density::Read)
                        .line_start()
                        .on_click(kit::clicked(cx, |root| {
                            root.app.library.search_everything();
                        })),
                    )
                })
                .into_any_element(),
        });
    }
    let handle = root.pages.library.keys.scroll().clone();
    // The list's place in the window, for its view and by the file at its top; then the page's
    // own move.
    // Back or Forward: the place the trail kept with the entry comes back first.
    if let Some(place) = root.app.library.take_restore_list() {
        root.pages.lists.restore(place);
    }
    let library = &root.app.library;
    let key = kit::PlaceKey::new("library-entries", root.app.campaigns.active_id())
        .view(&library.list_query());
    root.pages.lists.keep(&key, &handle, list.rows, |row| {
        library.row_file(row).map(|file| kit::RowKey::of(&file))
    });
    let place = root.pages.lists.place(&key);
    root.app.library.set_list_place(place);
    match (list.list_move, list.selected_row) {
        (Some(ListMove::Reveal), Some(row)) => handle.scroll_to_item(row, ScrollStrategy::Center),
        // Back or Forward: the list at its kept place, and the open row in view.
        (Some(ListMove::Restore), Some(row)) => {
            handle.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        _ => {}
    }
    root.pages.library.list_rows = list.rows;
    let index = index.clone();
    let row_keys = keys.clone();
    let rows = keys.fill(
        "library-entries",
        "Entries",
        root,
        kit::virtual_list::visible_rows(cx, move |root, row, _, cx| {
            let entry = root.app.library.entry_row(row, index.as_deref())?;
            let id = entry.id;
            let c = colors();
            let name: SharedString = entry.name.clone().into();
            let press = row_keys.clone();
            // A drag of the row carries its entry (`kit::drag::Entry`: folder, file, id): into a
            // note as its link, into an encounter as a creature.
            let drag = entry
                .entry
                .clone()
                .map(|file| (file, kit::drag::Ghost::new(icons::LIBRARY, name.clone())));
            Some(
                div()
                    .id(ElementId::Name(format!("library-entry-{id}").into()))
                    .w_full()
                    .with_tooltip(entry.hover.clone())
                    .child(
                        kit::Row::new(
                            ElementId::Name(format!("library-row-{id}").into()),
                            format!("{} · {}", entry.name, entry.subtitle),
                        )
                        .listed(press.listed())
                        .height(px(crate::design::ENTRY_ROW_HEIGHT))
                        .selected(entry.selected)
                        .unsaved(root.app.library.unsaved_entry() == Some(entry.id))
                        .drags(drag)
                        .child(
                            kit::v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .ty(if entry.selected {
                                            Type::Strong
                                        } else {
                                            Type::Body
                                        })
                                        .text_color(c.text)
                                        .truncate()
                                        .child(name),
                                )
                                .child(subtitle(&entry.subtitle)),
                        )
                        .on_click(cx.listener(
                            move |root, _, window, cx| {
                                press.act(root, row, window, cx);
                            },
                        )),
                    ),
            )
        }),
        cx,
    );
    root.pages.library.entry_keys = Some(keys);
    column
        .child(div().flex_1().min_h_0().pt(XS).child(rows))
        .into_any_element()
}

/// The Library list's rows by their notes, as the key list reads them (`Library::list_rows`).
struct EntryIds(Option<crate::library::model::ListRows>);

impl kit::RowIds for EntryIds {
    fn id(&self, row: usize) -> Option<SharedString> {
        self.0.as_ref()?.id(row).map(SharedString::from)
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.0.as_ref()?.row_of(id)
    }
}

/// The entry list's keys (`kit::Keys`): Up, Down, Page Up, Page Down, Home and End move the
/// active row, Enter or Space opens it as a press does (a draft keeps it: it opens beside, in
/// Lookup). A row copies its `[[link]]` on Ctrl+C and opens in Lookup on Ctrl+click or a middle
/// click; its menu (Shift+F10, right-click) lists both (`entry_commands`).
fn entry_keys(root: &mut SplatRoot, list: &ListView) -> kit::Keys<SplatRoot> {
    // A new list (other words, scope, section or filter) starts with no active row, as a
    // search starts at its first result; a change to the notes keeps it on its note.
    let query = root.app.library.list_query().cloned();
    let library = &mut root.pages.library;
    if library.entry_query != query {
        library.keys.reset();
        library.entry_query = query;
    }
    let open = list
        .selected_row
        .and_then(|row| root.app.library.list_rows()?.id(row));
    kit::Keys::new(
        list.rows,
        10,
        |root: &mut SplatRoot| &mut root.pages.library.keys,
        |root: &mut SplatRoot, row, window, cx| {
            if let Some(entry) = root.app.library.entry_row(row, None) {
                root.app.library.press_entry(entry.note);
                root.pages.library.find_after_open =
                    if !root.pages.library.keys.focused(window) && !root.app.library.dirty() {
                        super::reading(root)
                    } else {
                        None
                    };
                cx.notify();
            }
        },
    )
    .start_at(open)
    .rows(
        |root: &mut SplatRoot| std::rc::Rc::new(EntryIds(root.app.library.list_rows())),
        entry_commands,
    )
    .row_menus(|_| true)
}

/// What an entry's row does from its keys and its menu: the one list of its commands, so a new
/// command is one more item here.
fn entry_commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some((row, _)) = root.app.library.listed_note(id) else {
        return Vec::new();
    };
    let mut commands = entry_links(root, id);
    if commands.is_empty() {
        commands.push(kit::RowCommand::unavailable_link());
    }
    if let Some(revision) = root.app.library.delete_version(row) {
        commands.push(
            kit::RowCommand::keyed(
                kit::RowAction::Delete,
                "Delete entry",
                move |root: &mut SplatRoot, _, cx| {
                    root.app.library.delete_row(row, revision);
                    cx.notify();
                },
            )
            .blocked(root.app.library.page_locked()),
        );
    }
    commands
}

fn entry_links(root: &SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some((_, Some(file))) = root.app.library.listed_note(id) else {
        return Vec::new();
    };
    // The row's own file in the link index, by the one resolver a drag of the row uses: two
    // files can hold one id (a sync conflict's copy, two packages), and each row acts on its
    // own. A file the index does not hold, or no link can name alone, has no Copy link.
    let Some(index) = super::link_index(root) else {
        return Vec::new();
    };
    let Ok(position) = index.at_entry_file(&file) else {
        return Vec::new();
    };
    let Ok(link) = crate::gui::links::written_link(
        &index,
        position,
        None,
        splat_content_ui::note_editor::LinkContext::Prose,
    ) else {
        return Vec::new();
    };
    let link = link.text().to_owned();
    let owner = SharedString::from(id.to_owned());
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            "Copy link",
            move |root: &mut SplatRoot, window, cx| {
                root.pages
                    .library
                    .keys
                    .copy_link(owner.clone(), link.clone(), window, cx);
            },
        ),
        kit::RowCommand::keyed(
            kit::RowAction::Beside,
            "Open in Lookup",
            move |root: &mut SplatRoot, _, cx| {
                root.app.open_library_file(&file);
                cx.notify();
            },
        ),
    ]
}

/// The campaign scope with no entries of its own: the scope drop-down, then a pane with
/// the open form or the empty state, and the page's footer.
pub(super) fn empty_scope(
    root: &mut SplatRoot,
    _width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let body = if let Some(form) = forms::active(root, window, cx) {
        form
    } else {
        kit::v_flex()
            .items_start()
            .gap(S)
            .child(kit::icon(icons::LIBRARY, Type::Title, c.muted))
            .child(kit::text(Type::Title, c.text, "No entries of your own yet"))
            .child(
                kit::wrapping_row()
                    .child(kit::text(Type::Body, c.muted, "Copy an "))
                    .child(kit::link("library-can-use", "entry you can use").on_click(
                        kit::clicked(cx, |root| {
                            root.app.library.show_usable();
                        }),
                    ))
                    .child(kit::text(Type::Body, c.muted, ", or make a new one here.")),
            )
            .child(
                kit::Button::primary("library-empty-scope-new", "New entry")
                    .opens_form()
                    .icon(icons::ADD)
                    .on_click(kit::clicked(cx, |root| {
                        root.app.library.open_new_entry();
                    })),
            )
            .into_any_element()
    };
    let lines = root.app.library.form_footer(&root.app.campaigns);
    let scope = kit::UndoScope::new("library-empty-scope");
    let mut pane = kit::Pane::new("library-empty-scope")
        .scope(&scope)
        .child(body);
    for line in footer::render(&scope, lines, cx) {
        pane = pane.footer(line);
    }
    kit::v_flex()
        .size_full()
        .gap(L)
        .child(div().w(px(166.0)).child(scope_menu(root, cx)))
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}
