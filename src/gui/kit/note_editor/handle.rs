//! What a page does to a note editor from outside, in bytes of the whole note.
use super::link_source::NamePlace;
use super::state::{Ed, NoteState, Reveal, edit, event, host, target};
use super::{NoteHandle, NoteRead};
use crate::gui::theme::Type;
use gpui::{App, AppContext as _, Bounds, Focusable as _, Pixels, SharedString, Window, px};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::fresh_line_at;
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
use splat_note_editor::{FreshLine, NoteModel, PartRule, Toward};
use std::ops::Range;

impl NoteHandle {
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        Self::of(placeholder.into(), NoteModel::new(""), window, cx)
    }

    pub fn part(
        placeholder: impl Into<SharedString>,
        rule: PartRule,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let model = NoteModel::new("").with_part(rule);
        Self::of(placeholder.into(), model, window, cx)
    }

    fn of(placeholder: SharedString, model: NoteModel, window: &mut Window, cx: &mut App) -> Self {
        Self(cx.new(|cx| NoteState::new(placeholder, model, window, cx)))
    }

    fn program(&self, window: &mut Window, cx: &mut App, act: impl FnOnce(&mut NoteModel)) {
        host(&self.0, window, cx, |ed| ed.program(act));
    }

    pub fn read(&self, cx: &App) -> NoteRead {
        self.0.read(cx).read()
    }

    pub(crate) fn search(&self, cx: &App) -> crate::gui::kit::FindHandle {
        self.0.read(cx).search.clone()
    }

    /// Opens the bar as from the note, so that its Escape goes to the match there.
    pub(crate) fn find(&self, replace: bool, window: &mut Window, cx: &mut App) {
        self.search(cx).in_editor(self, replace, window, cx);
    }

    pub(crate) fn has_results(&self, window: &Window, cx: &App) -> bool {
        self.0.read(cx).picker.has_results()
            || crate::gui::kit::spelling::result(self.0.entity_id(), window, cx) != (None, None)
    }

    pub(crate) fn result_lines(
        &self,
        id: &gpui::ElementId,
        window: &Window,
        cx: &App,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>) {
        let made = super::results::made_lines(&self.0, id, window, cx);
        (made, super::spelling::spell_result(&self.0, window, cx))
    }

    pub(in crate::gui::kit) fn find_selection(
        &self,
        cx: &App,
    ) -> Option<(gpui::EntityId, Range<usize>, String)> {
        let model = &self.0.read(cx).model;
        // A selection over several blocks is no phrase to look for.
        let range = model.selection().filter(|_| !model.holding())?.range();
        let display = model.display()?;
        let words = display.text.get(display.selection.range())?;
        (words.len() <= 512 && !words.contains(['\r', '\n']) && !words.trim().is_empty())
            .then(|| (self.0.entity_id(), range, words.to_owned()))
    }

    pub(crate) fn story_title(
        &self,
        words: &str,
        task: crate::sessions::StoryTask,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.focus(window, cx);
        event(&self.0, window, cx, |ed| {
            ed.resume_name(words, NamePlace::Storyline(task))
        })
    }

    pub(crate) fn change_link(&self, at: usize, window: &mut Window, cx: &mut App) -> bool {
        event(&self.0, window, cx, |ed| {
            !ed.composing() && ed.change_link(at)
        })
    }

    pub(crate) fn insert_link(
        &self,
        key: &super::NoteKey,
        at_rest: impl FnOnce(&mut String, &str) -> Result<Range<usize>, String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let added = edit(&self.0, window, cx, |ed| ed.insert_link(key, at_rest))?;
        self.mark_passage(added, window, cx);
        self.focus(window, cx);
        self.show_caret(window, cx);
        Ok(())
    }

    pub fn pick_link(&self, window: &mut Window, cx: &mut App) -> bool {
        self.focus(window, cx);
        event(&self.0, window, cx, |ed| {
            !ed.composing() && ed.links_selection(true)
        })
    }

    pub fn window(&self, cx: &App) -> Range<usize> {
        self.0.read(cx).window()
    }

    pub fn caret(&self, cx: &App) -> usize {
        self.read(cx).caret()
    }

    pub fn toggle_source(&self, window: &mut Window, cx: &mut App) {
        host(&self.0, window, cx, |ed| ed.toggle_source());
    }

    pub fn is_source(&self, cx: &App) -> bool {
        self.0.read(cx).model.is_source()
    }

    pub fn set_caret(&self, at: usize, window: &mut Window, cx: &mut App) {
        self.select(at..at, window, cx);
    }

    pub(crate) fn show_caret(&self, window: &mut Window, cx: &mut App) {
        host(&self.0, window, cx, |ed| ed.reveal_caret());
    }

    pub(crate) fn jump_to(&self, at: usize, window: &mut Window, cx: &mut App) {
        host(&self.0, window, cx, |ed| {
            ed.program(|model| model.jump_to(at));
            ed.reveal_caret();
        });
    }

    pub(crate) fn show_passage(&self, bytes: Range<usize>, window: &mut Window, cx: &mut App) {
        let to = Reveal::Passage(bytes.start);
        self.jump_to(bytes.start, window, cx);
        self.mark_passage(bytes, window, cx);
        self.0.update(cx, |state, _| state.reveal = Some(to));
    }

    /// A passage that a search found keeps its mark until the text changes or another search ends it.
    pub(crate) fn show_match(&self, bytes: Range<usize>, window: &mut Window, cx: &mut App) {
        self.show_passage(bytes.clone(), window, cx);
        self.0.update(cx, |state, _| {
            let reveal = state.reveal.take();
            state.mark_passage(bytes, None);
            state.reveal = reveal;
        });
    }

    pub(crate) fn mark_passage(&self, bytes: Range<usize>, window: &mut Window, cx: &mut App) {
        const MARK: std::time::Duration = std::time::Duration::from_secs(2);
        let until = cx.background_executor().now() + MARK;
        self.0.update(cx, |state, _| {
            state.mark_passage(bytes, Some(until));
        });
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(MARK).await;
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }

    pub(crate) fn move_to_end(&self, window: &mut Window, cx: &mut App) {
        self.program(window, cx, |model| model.move_to_edge(Toward::End));
    }

    pub fn open_line(&self, line: FreshLine, window: &mut Window, cx: &mut App) {
        host(&self.0, window, cx, |ed| {
            ed.program(|model| model.open_line(line));
            ed.reveal_caret();
        });
    }

    pub fn at_caret(
        &self,
        revision: BodyRevision,
        words: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Edit> {
        host(&self.0, window, cx, |ed| {
            if ed.read().revision? != revision {
                return None;
            }
            ed.program(|model| {
                let selection = model.selection()?;
                if !selection.range().is_empty() {
                    model.set_selection(model.caret(selection.head.get()));
                }
                model.insert(words)
            })
        })
    }

    pub fn select(&self, range: Range<usize>, window: &mut Window, cx: &mut App) {
        self.select_with_direction(range, false, window, cx);
    }

    pub fn select_with_direction(
        &self,
        range: Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.program(window, cx, |model| {
            model.set_selection(model.select(range, reversed));
        });
    }

    pub fn follow(&self, now: &Snapshot, window: &mut Window, cx: &mut App) {
        host(&self.0, window, cx, |ed| ed.follow(now));
    }

    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<Bounds<Pixels>> {
        self.0.read(cx).bounds_at(at, cx)
    }

    pub fn caret_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.bounds_at(self.caret(cx), cx)
    }

    pub fn at_rest(&self, cx: &App) -> bool {
        self.0.read(cx).model.selection().is_none()
    }

    pub(crate) fn has_selection(&self, cx: &App) -> bool {
        let selection = self.0.read(cx).model.selection();
        selection.is_some_and(|now| !now.range().is_empty())
    }

    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.0.read(cx).owns_keys(window, cx)
    }

    pub fn composing(&self, window: &mut Window, cx: &mut App) -> bool {
        host(&self.0, window, cx, |ed| ed.composing())
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        host(&self.0, window, cx, |ed| {
            ed.program(NoteModel::open);
            ed.keyboard_to_note();
        });
    }

    /// The caret of a page that opens: where the DM left it, at the end of the words that they
    /// selected. A note with no caret yet gets it on the line for its first words. With that line
    /// out of view, the first prose in view comes before it. The view stays.
    pub(crate) fn focus_in_place(
        &self,
        first: Option<(BodyRevision, FreshLine)>,
        window: &mut Window,
        cx: &mut App,
    ) {
        host(&self.0, window, cx, |ed| {
            let left = ed.model.selection().map(|left| left.range());
            let (column, row) = (ed.scroll.bounds(), ed.size.line(Type::Prose));
            let first = first.filter(|(revision, _)| ed.read().revision == Some(*revision));
            let source = ed.model.source();
            let first = first
                .map(|(_, line)| line)
                .filter(|line| ed.model.takes_words(*line));
            let first = first.unwrap_or_else(|| fresh_line_at(source, source.len()));
            let shows = |at| {
                let top = ed.top_of(at, ed.cx);
                top.is_some_and(|top| top >= column.top() && top + row <= column.bottom())
            };
            let prose = |line: Range<usize>| match ed.model.is_prose(line.start) {
                true if shows(line.start) => line,
                _ => 0..0,
            };
            let prose = ed.first_line(prose, ed.cx).filter(|_| !shows(first.at));
            let view = ed.line_in_view(|line| line, ed.cx);
            let reveal = ed.reveal.take();
            let rests = left.is_none();
            ed.program(|model| match (left, prose) {
                (Some(left), _) if left.is_empty() => model.open(),
                (Some(left), _) => model.set_selection(model.caret(left.end)),
                (None, Some((at, _))) => model.set_selection(model.caret(at)),
                (None, None) => model.open_line_in_space(first),
            });
            ed.reveal = reveal.or(view.map(|(at, top)| Reveal::Keep(at, top)));
            ed.view_stays = true;
            ed.keyboard_to_note();
            if !rests {
                let area = ed.input.read(ed.cx).focus_handle(ed.cx);
                crate::gui::kit::focus::restored(&area, ed.window, ed.cx);
                #[cfg(test)]
                crate::gui::kit::probe::note_landed("in place");
            }
        });
    }

    pub fn input_handler(&self, cx: &App) -> gpui::ElementInputHandler<TextareaState> {
        let input = self.0.read(cx).input.clone();
        let bounds = input.read(cx).input_bounds();
        gpui::ElementInputHandler::new(bounds, input)
    }

    /// Pastes for the page when no control has the keyboard, unless the note moves first.
    pub(crate) fn paste_from_page(
        &self,
        mut item: Option<gpui::ClipboardItem>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let kept = target(&self.0.read(cx).model);
        let note = self.clone();
        window.defer(cx, move |window, cx| {
            use gpui::InputHandler as _;
            if edit(&note.0, window, cx, |ed| target(&ed.model)) != kept {
                return;
            }
            note.focus(window, cx);
            let took = edit(&note.0, window, cx, |ed| {
                ed.shows_hidden() || ed.paste(&mut item)
            });
            if !took && let Some(words) = item.and_then(|item| item.text()) {
                let words = splat_content_ui::note_editor::normalise_line_endings(&words);
                note.input_handler(cx)
                    .replace_text_in_range(None, &words, window, cx);
            }
        });
    }
}

#[cfg(test)]
impl NoteHandle {
    pub(crate) fn marked(&self, cx: &App) -> Option<Range<usize>> {
        self.0.read(cx).passage(cx)
    }

    pub(crate) fn folds(&self, cx: &App) -> splat_content_ui::note_editor::folds::FoldOwner {
        self.0.read(cx).folded.owner()
    }

    pub(crate) fn holds_drop(&self, cx: &App) -> bool {
        self.0.read(cx).holds_drop()
    }

    pub(crate) fn link_rows(&self, cx: &mut App) -> Option<usize> {
        let list = self.0.read(cx).picker.open.as_ref()?.list.clone()?;
        Some(list.count(cx))
    }

    pub(crate) fn link_press_active(&self, window: &mut Window, cx: &mut App) {
        let open = self.0.read(cx).picker.open.clone();
        if let Some(list) = open.and_then(|open| open.list) {
            let enter = gpui::Keystroke::parse("enter").expect("a key");
            list.key(&enter, window, cx);
        }
    }

    pub fn compose(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;
        self.input(cx).update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    pub fn commit(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;
        self.input(cx).update(cx, |input, cx| {
            input.replace_text_in_range(None, text, window, cx);
        });
    }

    pub(crate) fn model<R>(&self, cx: &App, read: impl FnOnce(&NoteModel) -> R) -> R {
        read(&self.0.read(cx).model)
    }

    pub(crate) fn drawn_caret(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let state = self.0.read(cx);
        state.model.seat()?;
        let caret = state.input.read(cx).prepaint_caret_geometry()?;
        Some(caret.cursor_bounds())
    }

    pub(crate) fn drawn_point(&self, at: usize, cx: &App) -> Option<gpui::Point<Pixels>> {
        self.0.read(cx).probe.point(at)
    }

    pub(crate) fn scroll(&self, cx: &App) -> gpui::ScrollHandle {
        self.0.read(cx).scroll.clone()
    }

    pub(crate) fn input(&self, cx: &App) -> gpui::Entity<TextareaState> {
        self.0.read(cx).input.clone()
    }
}
