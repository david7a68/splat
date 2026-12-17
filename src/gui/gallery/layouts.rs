//! Working layouts, built with the same templates as the campaign pages.
use super::{Gallery, Host, Sample, icons, kit, theme};
use crate::design::save_row::{DraftOrigin, DraftState, Primary};
use crate::matching::choices::ChoiceList;
use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement, ParentElement, Pixels, RenderOnce, Styled,
    Window, div, px,
};
use kit::{
    field::SearchEdit,
    picker::{Hosted, Indexed},
};
use theme::{Density, FORM_WIDTH, L, LIST_MEASURE, READER_MEASURE, S};

const PLACES: [&str; 6] = [
    "Quiet Harbor",
    "The ferry",
    "Sunken gate",
    "Old watchtower",
    "Hollow Keep",
    "The north road",
];

struct Note {
    place: &'static str,
    title: String,
    words: gpui::SharedString,
}

#[derive(Clone, PartialEq, Eq)]
struct Settings {
    party: String,
    players: i64,
    reminders: bool,
    instruction: String,
}

pub(super) struct Samples {
    places: ChoiceList<&'static str>,
    notes: Vec<Note>,
    query: String,
    matches: Vec<usize>,
    list: kit::KeyList,
    preview_find: kit::FindHandle,
    preview_scroll: gpui::ScrollHandle,
    preview_jump: kit::markdown::PaneJump<usize>,
    preview_match: Option<kit::markdown::Excerpt>,
    selected: usize,
    saved: Settings,
    draft: Settings,
    focus_about: std::cell::Cell<bool>,
}

impl Default for Samples {
    fn default() -> Self {
        let notes = (0..96).map(|at| {
            let place = PLACES[at % PLACES.len()];
            let next = PLACES[(at + 1) % PLACES.len()];
            let watches = if at == 1 {
                "\n\n| Guard | First watch | Second watch | Third watch | Fourth watch | Fifth watch | Sixth watch | Seventh watch | Eighth watch | Ninth watch |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n| Mira | Gate | West bank | Ford | Inn | Stables | Manor | Tower | Market | Wharf |"
            } else {
                ""
            };
            Note {
                place,
                title: format!("Session {} · {place}", at + 1),
                words: format!(
                    "## {place}\n\nMira found a **silver key** in the ferryman’s coat. The seal on its bow is [[#Next time|a clue]].\n\n## Next time\n\n- Ask who sent the letter.\n- Follow the tracks to {next}.{watches}",
                ).into(),
            }
        }).collect::<Vec<_>>();
        let saved = Settings {
            party: "The Emberfall Marches".into(),
            players: 4,
            reminders: true,
            instruction: "Check the marching order.\nAsk who is carrying the silver key.".into(),
        };
        Self {
            places: ChoiceList::new(PLACES.map(|place| (place, place.to_owned(), None))),
            matches: (0..notes.len()).collect(),
            notes,
            query: String::new(),
            list: kit::KeyList::default(),
            preview_find: kit::FindHandle::default(),
            preview_scroll: gpui::ScrollHandle::new(),
            preview_jump: Default::default(),
            preview_match: None,
            selected: 0,
            draft: saved.clone(),
            focus_about: Default::default(),
            saved,
        }
    }
}

impl Samples {
    fn filter(&mut self, words: &str) {
        self.query = words.to_owned();
        let search = words.trim().to_lowercase();
        self.matches = self
            .notes
            .iter()
            .enumerate()
            .filter(|(_, note)| note.title.to_lowercase().contains(&search))
            .map(|(at, _)| at)
            .collect();
        self.list.reset();
        if !self.matches.is_empty() {
            self.list.select(0);
        }
    }

    fn state(&self) -> DraftState<'static> {
        DraftState::new(
            DraftOrigin::Saved,
            (self.saved != self.draft).into(),
            Primary::Draft,
        )
    }

    pub(super) fn save(&mut self) {
        if self.state().can_save() {
            self.saved.clone_from(&self.draft);
        }
    }

    fn discard(&mut self) {
        self.draft.clone_from(&self.saved);
    }
}

#[derive(IntoElement)]
struct PlaceSearch<V: Host> {
    view: Entity<V>,
    field: Div,
    input: SearchEdit,
}

impl<V: Host> RenderOnce for PlaceSearch<V> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { view, field, input } = self;
        let words = input.words.as_ref();
        if PLACES.contains(&words) {
            return kit::v_flex().gap(theme::XS).child(field).child(
                kit::creature_filter::chip("g-place-chip".into(), words)
                    .on_click(move |_, window, cx| input.replace("", window, cx)),
            );
        }
        // Type the start of a place for a completion. Other words search the session titles.
        if words.is_empty()
            || !PLACES.iter().any(|place| {
                place
                    .get(..words.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(words))
            })
        {
            return field;
        }
        Hosted::suggestions(
            "g-places".into(),
            (field, input),
            px(320.),
            |input, cx| {
                let source = Indexed::new(|root: &V| Some(((), &root.gallery().layouts.places)));
                let edit = input.clone();
                let picker = Hosted::new(
                    "g-place-options",
                    "Places",
                    (source, view),
                    None,
                    move |_, pick, window, cx| {
                        if let kit::Pick::Row(place) = pick {
                            edit.replace(place, window, cx);
                        }
                        kit::Answer::Took
                    },
                    cx,
                )
                .compact();
                picker.set_words(&input.words, cx);
                picker
            },
            window,
            cx,
        )
    }
}

pub(super) fn editor<V: Host>(
    root: &mut V,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let samples = &mut root.gallery_mut().layouts;
    samples.preview_jump.shown(Some(&samples.selected));
    let count = samples.matches.len();
    let keys = kit::Keys::new(
        count,
        samples.list.page(Density::Scan.row(), 10),
        |root: &mut V| &mut root.gallery_mut().layouts.list,
        |root, at, _, cx| {
            let samples = &mut root.gallery_mut().layouts;
            if let Some(&index) = samples.matches.get(at) {
                samples.selected = index;
                let note = &samples.notes[index];
                let terms = crate::matching::search_terms(&samples.query, false);
                samples.preview_match =
                    crate::matching::first_found(&note.words, &terms).map(|range| {
                        kit::markdown::Excerpt::new(
                            crate::world::note_id(&note.title),
                            range,
                            &samples.preview_scroll,
                        )
                    });
                cx.notify();
            }
        },
    );
    let mut search = kit::TextField::search_for(
        "g-find",
        samples.query.clone(),
        "Find a session",
        "Find a session",
        cx,
        |root, words| {
            root.gallery_mut().layouts.filter(words);
        },
    )
    .clearable("g-clear", "Clear search");
    let place = samples.notes[samples.selected].place;
    let input = search.search_edit(window, cx);
    let here = input.clone();
    let search = search.search_tool(
        kit::IconButton::new("g-here", icons::FILTER, format!("Find sessions at {place}"))
            .on_click(move |_, window, cx| here.replace(place, window, cx)),
    );
    let search = PlaceSearch {
        view: cx.entity(),
        field: keys.field(search, cx),
        input,
    };
    let rows = if count == 0 {
        kit::secondary_text("No sessions match.").into_any_element()
    } else {
        let row_keys = keys.clone();
        let rows = kit::virtual_list::visible_rows(cx, move |root, at, _, cx| {
            let samples = &root.gallery().layouts;
            let &index = samples.matches.get(at)?;
            let title = samples.notes[index].title.clone();
            Some(
                kit::Row::new(
                    gpui::ElementId::Name(format!("g-session-{index}").into()),
                    title.clone(),
                )
                .bind(&row_keys, at, cx.weak_entity())
                .selected(samples.selected == index)
                .child(kit::body_text(title).truncate()),
            )
        });
        keys.fill("g-sessions", "Sample sessions", root, rows, cx)
    };

    let list = kit::Pane::new("g-list")
        .flush()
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
    let source = kit::TextEditor::new(("g-draft", index), note.words.clone())
        .name("Session notes")
        .markdown_source()
        .fill()
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            let samples = &mut root.gallery_mut().layouts;
            samples.notes[index].words = words.to_owned().into();
            samples.preview_match = None;
        }));
    let editor = kit::Pane::editor(
        "g-editor",
        &kit::UndoScope::new("g-editor"),
        kit::heading(kit::Heading::Panel(&note.title), true),
        source,
    );
    // The preview never takes space from the editor at a narrow width. Account
    // for the list at its widest, including both gutters and the scrollbar.
    let wide = width >= READER_MEASURE + FORM_WIDTH * 2.0 + theme::XL;
    let mut detail = kit::flex_row().size_full().gap(L).child(
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .max_w(LIST_MEASURE)
            .child(editor),
    );
    if wide {
        let find = samples.preview_find.clone();
        let document = crate::world::note_id(&note.title);
        let reader = kit::Pane::form("g-preview", &kit::UndoScope::new("g-preview"))
            .header(
                kit::h_flex()
                    .justify_between()
                    .child(kit::heading(kit::Heading::Panel("Preview"), true))
                    .child(
                        kit::IconButton::new("g-find-preview", icons::SEARCH, "Find in preview")
                            .on_click(move |_, window, cx| find.open(window, cx)),
                    ),
            )
            .scroll(&samples.preview_scroll)
            .find(&samples.preview_find, "Find in preview")
            .child(
                kit::markdown(("g-read", index), note.words.clone())
                    .read_note()
                    .document(crate::lookup::NoteFile::new(document, &note.title))
                    .on_note(cx.listener(move |root, to, _, cx| {
                        if let crate::lookup::card::Destination::Object {
                            id,
                            heading: Some(heading),
                            ..
                        } = to
                            && *id == document
                        {
                            let samples = &mut root.gallery_mut().layouts;
                            samples.preview_match = None;
                            samples.preview_jump.ask(
                                index,
                                document,
                                Some(heading.clone()),
                                &samples.preview_scroll,
                            );
                            cx.notify();
                        }
                    }))
                    .jump_in(&samples.preview_scroll)
                    .lands(samples.preview_jump.landing())
                    .excerpt(samples.preview_match.as_ref())
                    .find(&samples.preview_find),
            );
        detail = detail.child(div().w(FORM_WIDTH).h_full().child(reader));
    }
    kit::ListDetail::preview(
        Sample(()),
        "gallery-columns",
        px(320.),
        px(240.)..READER_MEASURE,
        list,
    )
    .detail(detail)
    .into_any_element()
}

pub(super) fn settings<V: Host>(
    gallery: &Gallery,
    width: Pixels,
    cx: &mut Context<V>,
) -> AnyElement {
    let sample = &gallery.layouts;
    let draft = &sample.draft;
    let save = kit::SaveRow::new(
        crate::SettingsForm::RunSettings,
        "Save sample",
        &sample.state(),
    )
    .key(true)
    .on_save(kit::clicked(cx, |root| root.gallery_mut().layouts.save()))
    .on_discard(kit::clicked(cx, |root| {
        root.gallery_mut().layouts.discard()
    }));
    let party = kit::v_flex()
        .child(kit::heading(kit::Heading::Panel("Party"), true))
        .child(
            kit::TextField::new("g-party", draft.party.clone())
                .on_change(kit::on_edit(cx, |root, name: &str| {
                    root.gallery_mut().layouts.draft.party = name.to_owned();
                }))
                .field("Party name", None, None),
        )
        .child(kit::field(
            "Players",
            None,
            None,
            kit::Stepper::new("g-players", "Players", draft.players, 1..=12)
                .on_escape(kit::on_act(cx, |root| {
                    let sample = &mut root.gallery_mut().layouts;
                    sample.draft.players = sample.saved.players;
                }))
                .on_change(kit::on_edit(cx, |root, count: &i64| {
                    root.gallery_mut().layouts.draft.players = *count
                })),
        ));
    let reminders = kit::v_flex()
        .child(kit::heading(kit::Heading::Panel("At the table"), true))
        .child(kit::Switch::new("g-reminders", "Show a reminder", draft.reminders)
            .on_click(kit::clicked(cx, |root| {
                let draft = &mut root.gallery_mut().layouts.draft;
                draft.reminders = !draft.reminders;
            })))
        .child(kit::gap(S))
        .child(kit::field("Opening reminder", None, None,
            kit::TextEditor::new("g-instruction", draft.instruction.clone()).name("Opening reminder")
                .on_change(kit::on_edit(cx, |root, words: &str| root.gallery_mut().layouts.draft.instruction = words.to_owned()))))
        .child(kit::Section::new("g-about", "About this example", false)
            .focus(sample.focus_about.take())
            .child(kit::help("Resize the window to see the groups move. Save and Discard affect only this sample.")));
    kit::Pane::form("g-settings", &kit::UndoScope::new("g-settings"))
        .header(
            kit::v_flex()
                .w(kit::FormLayout::new(width).groups_width())
                .child(save)
                .child(kit::rule())
                .child(kit::gap(L)),
        )
        .child(kit::FormLayout::new(width).groups(party, reminders))
        .footer(
            kit::Message::new(
                kit::Tone::Info,
                "These settings last until you close the gallery.",
            )
            .action(kit::Link::new("g-find-about", "Go to About").on_click(
                kit::clicked(cx, |root| {
                    root.gallery().layouts.focus_about.set(true);
                }),
            )),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::super::{Gallery, Host};
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;

    #[test]
    fn edits_follow_the_sample_across_search_and_settings() {
        let mut shell = Shell::new("gallery-edit", Seed::Campaign);
        shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
        shell.click("List and editor");
        shell.replace_in("Session notes", "A note about the key.");
        shell.type_in("Find a session", "ferry");
        shell.press("enter");
        assert!(shell.shows_text("Session 2 · The ferry"));
        assert_eq!(shell.read(|root| root.gallery().layouts.selected), 1);
        shell.replace_in("Session notes", "A note about the river.");
        shell.press("ctrl-tab");
        shell.replace_in("Party name", "The travelers");
        shell.press("ctrl-s");
        shell.replace_in("Party name", "Another party");
        shell.click("id:run-settings-discard");
        shell.click("List and editor");
        shell.click("Clear search");
        shell.click("id:g-session-0");
        assert!(shell.shows_text("Session 1 · Quiet Harbor"));
        shell.read(|root| {
            let samples = &root.gallery().layouts;
            assert_eq!(samples.selected, 0);
            assert_eq!(&*samples.notes[0].words, "A note about the key.");
            assert_eq!(&*samples.notes[1].words, "A note about the river.");
            assert_eq!(samples.saved.party, "The travelers");
            assert_eq!(samples.draft.party, samples.saved.party);
        });
        shell.click("Find sessions at Quiet Harbor");
        shell.press("down enter");
        assert_eq!(
            shell.read(|root| root.gallery().layouts.selected),
            6,
            "the field filters by place and keeps the list keys"
        );
        shell.click("Remove filter Quiet Harbor");
        shell.type_text("the");
        shell.press("down enter");
        let query = |shell: &mut Shell| shell.read(|root| root.gallery().layouts.query.clone());
        assert_eq!(
            query(&mut shell),
            "The north road",
            "Enter takes the highlighted place"
        );
        shell.replace_in("Find a session", "th");
        shell.expect_unclipped("The ferry");
        shell.press("escape");
        assert!(
            !shell.has_target("The ferry"),
            "Escape closes the place list"
        );
        assert_eq!(query(&mut shell), "th", "Escape keeps the search words");
    }
}
