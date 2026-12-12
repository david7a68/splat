//! Spelling belongs to the window and the active campaign. Only the visible words
//! reach the dictionary. The editor keeps the source and bounds of this paint's marks.
use super::layer;
use crate::gui::theme::{HAIRLINE_WIDTH, XS, colors};
use gpui::{App, Bounds, EntityId, Pixels, Window, point};
use splat_content_ui::{
    note_editor::table::Cell,
    spelling::{self, File},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct State {
    root: Option<PathBuf>,
    file: Option<File>,
    checked: Option<Instant>,
    wake: Option<crate::state_context::Waker>,
    campaign_name: Option<String>,
    local_names: HashSet<String>,
    revisions: Option<(crate::design::memo::Revision, crate::design::memo::Revision)>,
    index: Option<u64>,
    names: spelling::Vocabulary,
    known: HashMap<String, bool>,
    owner: Option<EntityId>,
    problem: Option<(EntityId, String)>,
}

const EVERY: Duration = Duration::from_secs(2);

pub(crate) fn poll(root: &crate::gui::SplatRoot, window: &Window, cx: &mut App) {
    let state = &mut layer::of(window, cx).spelling;
    let app = &root.app;
    let campaign = app.campaigns.active_campaign();
    let path = campaign.as_ref().map(|c| &c.path);
    if state.root.as_ref() != path {
        *state = State {
            root: path.cloned(),
            file: path.map(|path| File::open(path)),
            ..State::default()
        };
    }
    if let (Some(file), Some(path)) = (&mut state.file, path) {
        if state.checked.is_none_or(|at| at.elapsed() >= EVERY) {
            if file.follow(path) {
                state.known.clear();
            }
            state.checked = Some(Instant::now());
        }
        state.wake = Some(root.ctx.waker());
    }
    let (linked, _, hand) = app.party.glance_revisions();
    let name = campaign.as_ref().map(|c| &c.name);
    if state.revisions != Some((linked, hand)) || state.campaign_name.as_ref() != name {
        state.campaign_name = name.cloned();
        state.local_names.clear();
        for name in app
            .party
            .reader
            .members
            .iter()
            .map(|m| &m.name)
            .chain(app.party.by_hand.members().iter().map(|m| &m.facts.name))
            .chain(name)
        {
            spelling::words(name, |_, word| {
                state.local_names.insert(spelling::key(word));
            });
        }
        state.revisions = Some((linked, hand));
        state.known.clear();
    }
    let index = app
        .lookup
        .index()
        .filter(|i| i.campaign.as_ref().map(|c| &c.path) == path);
    let generation = index.as_ref().map(|i| i.generation());
    if state.index != generation {
        state.names = index.map(|i| i.spelling.clone()).unwrap_or_default();
        state.index = generation;
        state.known.clear();
    }
}

pub(super) fn change(owner: EntityId, word: Option<&str>, window: &mut Window, cx: &mut App) {
    let state = &mut layer::of(window, cx).spelling;
    if let Some(file) = &mut state.file {
        if (word.is_none() && state.owner != Some(owner)) || word == file.added() {
            return;
        }
        state.problem = file.change(word).map(|problem| (owner, problem));
        if file.added() == word {
            state.owner = word.map(|_| owner);
        }
        state.checked = None;
        state.known.clear();
        window.refresh();
    }
}

pub(super) fn result<'a>(
    owner: EntityId,
    window: &Window,
    cx: &'a App,
) -> (Option<&'a str>, Option<&'a str>) {
    let state = layer::get(window, cx).map(|layers| &layers.spelling);
    (
        state
            .filter(|s| s.owner == Some(owner))
            .and_then(|s| s.file.as_ref()?.added()),
        state
            .and_then(|s| s.problem.as_ref())
            .filter(|(id, _)| *id == owner)
            .map(|(_, problem)| problem.as_str()),
    )
}

pub(super) fn can_add(window: &Window, cx: &App) -> Result<(), String> {
    let file = layer::get(window, cx)
        .and_then(|l| l.spelling.file.as_ref())
        .ok_or("Open a campaign first.")?;
    file.error().map_or(Ok(()), |error| Err(error.to_owned()))
}

#[derive(Clone)]
pub(super) struct Mark {
    pub range: Range<usize>,
    pub bounds: Bounds<Pixels>,
    pub cell: Option<Cell>,
}

#[derive(Default, Clone)]
pub(crate) struct Marks(Rc<RefCell<Vec<Mark>>>);

impl Marks {
    pub(super) fn find(&self, test: impl Fn(&Mark) -> bool) -> Option<Mark> {
        self.0.borrow().iter().find(|mark| test(mark)).cloned()
    }

    pub(super) fn draw(
        &self,
        bounds: Bounds<Pixels>,
        range: Option<Range<usize>>,
        cell: Option<Cell>,
        window: &mut Window,
    ) {
        if bounds.is_empty() || bounds.intersect(&window.content_mask().bounds).is_empty() {
            return;
        }
        underline(bounds, window);
        if let Some(range) = range {
            self.0.borrow_mut().push(Mark {
                range,
                bounds,
                cell,
            });
        }
    }
}

pub(super) fn skipped(skip: &[Range<usize>], word: &Range<usize>) -> bool {
    let next = skip.partition_point(|part| part.end <= word.start);
    skip.get(next).is_some_and(|part| part.start < word.end)
}

/// Include the parts of words across soft wraps at either edge of the viewport.
/// A bounded lookaround also keeps a single long unbroken paste cheap.
pub(super) fn check(
    text: &str,
    visible: Range<usize>,
    skip: impl Fn(&Range<usize>) -> bool,
    window: &Window,
    cx: &mut App,
) -> Vec<Range<usize>> {
    if visible.is_empty() {
        return vec![];
    }
    let start = text.floor_char_boundary(visible.start.saturating_sub(68));
    let end = text.ceil_char_boundary((visible.end + 68).min(text.len()));
    let state = &mut layer::of(window, cx).spelling;
    // Only a frame with visible note text needs a follow-up for outside edits.
    if let Some(wake) = state.wake.take() {
        wake.request_repaint_after(EVERY);
    }
    let mut bad = Vec::new();
    spelling::words(&text[start..end], |range, word| {
        let range = start + range.start..start + range.end;
        if range.end <= visible.start || range.start >= visible.end || skip(&range) {
            return;
        }
        let ok = state.known.get(word).copied().unwrap_or_else(|| {
            let ok = spelling::accepted(word, |key| {
                state.names.contains(key)
                    || state.local_names.contains(key)
                    || state.file.as_ref().is_some_and(|f| f.contains(key))
            });
            if state.known.len() >= 8192 {
                state.known.clear();
            }
            state.known.insert(word.to_owned(), ok);
            ok
        });
        if !ok {
            bad.push(range);
        }
    });
    bad
}

pub(super) fn underline(bounds: Bounds<Pixels>, window: &mut Window) {
    window.paint_underline(
        point(bounds.left(), bounds.bottom() - XS),
        bounds.size.width,
        &gpui::UnderlineStyle {
            thickness: HAIRLINE_WIDTH,
            color: Some(colors().result.error),
            wavy: true,
        },
    );
}

#[cfg(test)]
pub(super) fn checked(word: &str, window: &Window, cx: &App) -> bool {
    layer::get(window, cx).is_some_and(|l| l.spelling.known.contains_key(word))
}
