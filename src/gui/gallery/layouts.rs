//! Working layouts, built with the same templates as the campaign pages.
use super::{Host, kit, theme};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px};
use std::rc::Rc;
use theme::{Density, READER_MEASURE, S};

pub(super) struct Samples {
    pub players: crate::design::PendingCount,
    notes: Vec<(String, String)>,
    query: String,
    matches: Vec<usize>,
    index: Rc<kit::RowIndex>,
    places: kit::ListPlaces,
    list: kit::KeyList,
    pub selected: usize,
}

impl Default for Samples {
    fn default() -> Self {
        let notes = (1..=96)
            .map(|i| {
                (
                    format!("Session {i}"),
                    format!("## Session {i}\n\nMira found a **silver key**."),
                )
            })
            .collect::<Vec<_>>();
        let mut samples = Self {
            players: crate::design::PendingCount::new(4),
            matches: Vec::new(),
            index: Rc::default(),
            places: kit::ListPlaces::default(),
            notes,
            query: String::new(),
            list: kit::KeyList::default(),
            selected: 0,
        };
        samples.show((0..samples.notes.len()).collect());
        samples
    }
}

impl Samples {
    fn place(&self) -> kit::PlaceKey {
        kit::PlaceKey::new("g-sessions", None).view(&self.query)
    }

    pub(super) fn show(&mut self, matches: Vec<usize>) {
        let ids = matches.iter().map(|at| Some(at.to_string().into()));
        let index = kit::RowIndex::new(ids);
        // Each row here keeps one Session id. For several notes per row,
        // regrouped_by also takes the key of the row that now holds them.
        self.places
            .rebuilt_by(&self.place(), self.matches.len(), |row| {
                let at = self.matches[row];
                (kit::RowKey::of(&at), index.row_of(&at.to_string()))
            });
        self.matches = matches;
        self.index = Rc::new(index);
    }
}

pub(super) fn editor<V: Host>(root: &mut V, cx: &mut Context<V>) -> AnyElement {
    let samples = &mut root.gallery_mut().layouts;
    let count = samples.matches.len();
    samples
        .places
        .keep(&samples.place(), samples.list.scroll(), count, |at| {
            samples.matches.get(at).map(kit::RowKey::of)
        });
    let index = samples.index.clone();
    let keys = kit::Keys::new(
        count,
        samples.list.page(Density::Scan.row(), 10),
        |root: &mut V| &mut root.gallery_mut().layouts.list,
        move |_| index.clone(),
        |root, at, _, cx| {
            let samples = &mut root.gallery_mut().layouts;
            samples.selected = samples.matches[at];
            cx.notify();
            true
        },
    )
    .open_words("Open this session")
    .start_at(Some(samples.selected.to_string()))
    .with_reader(true, |_| true)
    .commands(|root, id| {
        let Some((title, _)) = id
            .parse::<usize>()
            .ok()
            .and_then(|at| root.gallery().layouts.notes.get(at))
        else {
            return Vec::new();
        };
        let mut commands = vec![kit::RowCommand::copy(
            id.to_owned().into(),
            format!("[[{title}]]"),
            |root: &mut V| &mut root.gallery_mut().layouts.list,
        )];
        if id == "0" {
            let up = kit::RowCommand::keyed(kit::RowAction::Earlier, "Move up", |_, _, _| {});
            commands.push(up.blocked(kit::key_list::move_blocked(true, true)));
            let down = kit::RowCommand::keyed(kit::RowAction::Later, "Move down", |_, _, _| {});
            commands
                .push(down.blocked(Some("The next session is locked. Finish editing it first.")));
        }
        commands
    });
    let search = kit::TextField::search_for(
        "g-find",
        samples.query.clone(),
        "Find a session",
        "Find a session",
        cx,
        |root, words| {
            let samples = &mut root.gallery_mut().layouts;
            samples.query = words.to_owned();
            let q = words.trim().to_lowercase();
            let matches = samples
                .notes
                .iter()
                .enumerate()
                .filter_map(|(at, (title, _))| title.to_lowercase().contains(&q).then_some(at))
                .collect();
            samples.show(matches);
            samples.list.reset();
        },
    )
    .clearable("g-clear", "Clear search");
    let search = keys.field(search, cx);
    if count > 0 && !samples.query.trim().is_empty() && keys.active(root).is_none() {
        keys.suggest(root, Some(0), true);
    }
    let samples = &root.gallery().layouts;
    let rows = if count == 0 {
        kit::NoMatches::new("g-find", "sessions", &samples.query).into_any_element()
    } else {
        let row_keys = keys.clone();
        let rows = kit::virtual_list::visible_rows(cx, move |root, at, _, cx| {
            let samples = &root.gallery().layouts;
            let &index = samples.matches.get(at)?;
            // This title names both the focused option and its More actions button.
            let title = samples.notes[index].0.clone();
            Some(
                kit::Row::new(
                    gpui::ElementId::Name(format!("g-session-{index}").into()),
                    title.clone(),
                )
                .bind(&row_keys, at, cx.weak_entity())
                .menu_after_content()
                .selected(samples.selected == index)
                .child(kit::body_text(title).flex_none())
                .children((index == 0).then(|| {
                    let help =
                        kit::markdown("g-session-link", "[Markdown help](https://commonmark.org/)")
                            .in_row()
                            .fields();
                    div().min_w_0().child(help)
                })),
            )
        });
        keys.fill("g-sessions", "Sample sessions", root, rows, cx)
    };

    let list = kit::Pane::new("g-list")
        .fixed()
        .header(
            kit::v_flex()
                .child(kit::group_heading("Sessions", count, true))
                .child(search)
                .child(kit::gap(S)),
        )
        .child(div().flex_1().min_h_0().child(rows));
    let samples = &root.gallery().layouts;
    let index = samples.selected;
    let note = &samples.notes[index];
    // The sample session keeps its id when the list is filtered. A panel
    // can give the selection back to this draft even if its pane moved.
    let source = kit::TextEditor::new(("g-draft", index), note.1.clone())
        .name("Session notes")
        .inset()
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            let samples = &mut root.gallery_mut().layouts;
            samples.notes[index].1 = words.to_owned();
        }));
    let editor = kit::Pane::editor(
        "g-editor",
        kit::heading(theme::Type::Heading, note.0.clone(), true),
        source,
    )
    .reads(note.0.clone());
    const LIST: kit::edge::ColumnId = kit::edge::ColumnId::new("gallery_list", "gallery sessions");
    let size = kit::EdgeColumn::list(LIST, px(320.), px(240.)..READER_MEASURE);
    let reader = kit::panes::on_read(div().size_full().child(editor), cx, |root| {
        root.gallery_mut().record("Read session");
    });
    kit::ListDetail::new("gallery-columns", size, list)
        .detail(kit::pane_step::reader(reader))
        .into_any_element()
}
