//! What a page does to a note editor from outside, in bytes of the whole note.
use super::state::{NoteState, Reveal, target};
use super::{NoteHandle, NoteRead};
use gpui::{App, AppContext as _, Bounds, Pixels, SharedString, Window, px};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
use splat_content_ui::note_editor::{FreshLine, NoteModel, PartRule, Toward};
use std::ops::Range;

impl NoteHandle {
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        Self::of(placeholder.into(), NoteModel::new(""), window, cx)
    }

    /// An editor of one part of the note.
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

    /// Changes the model for the page: its edits go to the draft at the end of the event.
    fn program(&self, window: &mut Window, cx: &mut App, act: impl FnOnce(&mut NoteModel)) {
        self.0.update(cx, |state, cx| {
            state.program(window, cx, act);
            state.defer_flush(window, cx);
        });
    }

    pub fn read(&self, cx: &App) -> NoteRead {
        self.0.read(cx).read()
    }

    pub(crate) fn search(&self, cx: &App) -> crate::gui::kit::FindHandle {
        self.0.read(cx).search.clone()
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
        let made = super::results::made_lines(&self.0, id, cx);
        (made, super::spelling::spell_result(&self.0, id, window, cx))
    }

    pub(in crate::gui::kit) fn find_selection(
        &self,
        cx: &App,
    ) -> Option<(gpui::EntityId, Range<usize>, String)> {
        let model = &self.0.read(cx).model;
        let range = model.selection()?.range();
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
        self.0.update(cx, |state, cx| {
            if state.composing(window, cx) {
                return false;
            }
            state.dm(window, cx, |_, _, _| ());
            state.story_title(words, task, cx)
        })
    }

    pub(crate) fn change_link(&self, at: usize, window: &mut Window, cx: &mut App) -> bool {
        self.0
            .update(cx, |state, cx| state.change_link(at, window, cx))
    }

    pub(crate) fn insert_link(
        &self,
        key: &super::NoteKey,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        self.0
            .update(cx, |state, cx| state.insert_link(key, window, cx))
    }

    pub fn pick_link(&self, window: &mut Window, cx: &mut App) -> bool {
        self.focus(window, cx);
        self.0.update(cx, |state, cx| {
            if state.composing(window, cx) {
                return false;
            }
            state.dm(window, cx, |_, _, _| ());
            state.links_selection(true, cx)
        })
    }

    /// The bytes of the note that this editor shows.
    pub fn window(&self, cx: &App) -> Range<usize> {
        self.0.read(cx).window()
    }

    pub fn caret(&self, cx: &App) -> usize {
        self.read(cx).caret()
    }

    pub fn toggle_source(&self, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |state, cx| state.toggle_source(window, cx));
    }

    pub fn is_source(&self, cx: &App) -> bool {
        self.0.read(cx).is_source()
    }

    pub fn set_caret(&self, at: usize, window: &mut Window, cx: &mut App) {
        self.select(at..at, window, cx);
    }

    pub(crate) fn jump_to(&self, at: usize, window: &mut Window, cx: &mut App) {
        self.program(window, cx, |model| model.jump_to(at));
        self.0.update(cx, |state, cx| state.reveal_caret(cx));
    }

    /// Jumps to a passage, puts it at the top and marks it for a moment.
    pub(crate) fn show_passage(&self, bytes: Range<usize>, window: &mut Window, cx: &mut App) {
        self.jump_to(bytes.start, window, cx);
        self.mark_passage(bytes, window, cx);
        self.0
            .update(cx, |state, _| state.reveal = Some(Reveal::Keep(px(0.))));
    }

    pub(crate) fn mark_passage(&self, bytes: Range<usize>, window: &mut Window, cx: &mut App) {
        const MARK: std::time::Duration = std::time::Duration::from_secs(2);
        self.0.update(cx, |state, _| {
            state.mark_passage(bytes, std::time::Instant::now() + MARK);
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
        self.program(window, cx, |model| model.open_line(line));
        self.0.update(cx, |state, cx| state.reveal_caret(cx));
    }

    /// The edit that puts words at the caret, for the page to give to its draft.
    pub fn at_caret(
        &self,
        revision: BodyRevision,
        words: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Edit> {
        self.0.update(cx, |state, cx| {
            if state.read().revision? != revision {
                return None;
            }
            state.program(window, cx, |model| {
                let selection = model.selection()?;
                if !selection.range().is_empty() {
                    model.set_selection(model.caret(selection.head.get()));
                }
                NoteState::insert(model, words)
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
        self.0.update(cx, |state, cx| state.follow(now, window, cx));
    }

    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<Bounds<Pixels>> {
        let state = self.0.read(cx);
        let model = &state.model;
        if !model.window().holds(at) {
            return None;
        }
        let at = model.shown(model.seat()?.seat(model.byte(at))?);
        state.input.read(cx).range_to_bounds(&(at..at))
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
        self.0.update(cx, |state, cx| state.composing(window, cx))
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.program(window, cx, NoteModel::open);
        self.0
            .update(cx, |state, cx| state.keyboard_to_note(window, cx));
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
            let now = note.0.update(cx, |state, cx| {
                state.dm(window, cx, |model, _, _| target(model))
            });
            if now != kept {
                return;
            }
            note.focus(window, cx);
            let took = note.0.update(cx, |state, cx| {
                state.input(window, cx, |state, window, cx| {
                    state.paste(&mut item, window, cx)
                })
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
    pub(crate) fn folds(&self, cx: &App) -> splat_content_ui::note_editor::folds::FoldOwner {
        self.0.read(cx).folded.owner()
    }

    pub(crate) fn holds_drop(&self, cx: &App) -> bool {
        self.0.read(cx).holds_drop()
    }

    pub(crate) fn link_rows(&self, cx: &mut App) -> Option<usize> {
        let list = self.0.read(cx).picker.list()?;
        Some(list.count(cx))
    }

    pub(crate) fn link_press_active(&self, window: &mut Window, cx: &mut App) {
        if let Some(list) = self.0.read(cx).picker.list() {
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
