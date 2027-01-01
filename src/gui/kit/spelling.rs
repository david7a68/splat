//! The spelling of the words in view, with the campaign's own words and names.
use super::layer;
use crate::design::{ResultOrder, memo::Revision};
use crate::gui::theme::{HAIRLINE_WIDTH, XS, colors};
use crate::state_context::{StateContext, Waker};
use gpui::{App, Bounds, EntityId, Pixels, Window, point};
use splat_content_ui::{
    lookup::ContentIndex,
    persistence::Campaign,
    spelling::{self, File},
};
use splat_note_editor::table::Cell;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct State {
    root: Option<PathBuf>,
    file: Option<File>,
    checked: Option<Instant>,
    wake: Option<Waker>,
    campaign_name: Option<String>,
    local_names: HashSet<String>,
    revisions: Option<(Revision, Revision)>,
    index: Option<u64>,
    names: spelling::Vocabulary,
    known: HashMap<String, bool>,
    owner: Option<(EntityId, ResultOrder)>,
    problem: Option<(EntityId, String)>,
}

const EVERY: Duration = Duration::from_secs(2);

pub(crate) fn poll<'a>(
    ctx: &StateContext,
    campaign: Option<&'a Campaign>,
    revisions: (Revision, Revision),
    names: impl Iterator<Item = &'a str>,
    index: Option<&ContentIndex>,
    window: &Window,
    cx: &mut App,
) {
    let state = &mut layer::of(window, cx).spelling;
    let path = campaign.map(|c| &c.path);
    if state.root.as_ref() != path {
        *state = State {
            root: path.cloned(),
            file: path.map(|path| File::open(path)),
            ..State::default()
        };
    }
    if let (Some(file), Some(path)) = (&mut state.file, path) {
        state.wake = Some(ctx.waker());
        if state.checked.is_none_or(|at| at.elapsed() >= EVERY) {
            state.checked = Some(Instant::now());
            if file.follow(path) {
                state.known.clear();
            }
        }
    }
    let name = campaign.map(|c| &c.name);
    if state.revisions != Some(revisions) || state.campaign_name.as_ref() != name {
        state.campaign_name = name.cloned();
        state.local_names.clear();
        for name in names.chain(name.map(String::as_str)) {
            spelling::words(name, |_, word| {
                state.local_names.insert(spelling::key(word));
            });
        }
        state.revisions = Some(revisions);
        state.known.clear();
    }
    let index = index.filter(|index| index.campaign.as_ref().map(|c| &c.path) == path);
    let generation = index.map(ContentIndex::generation);
    if state.index != generation {
        state.names = index.map(|i| i.spelling.clone()).unwrap_or_default();
        state.index = generation;
        state.known.clear();
    }
}

/// Adds a word to the campaign's words. `None` takes back the word that this editor added.
pub fn change(owner: EntityId, word: Option<&str>, window: &mut Window, cx: &mut App) {
    let state = &mut layer::of(window, cx).spelling;
    let theirs = word.is_none() && state.owner.map(|(editor, _)| editor) != Some(owner);
    let Some(file) = state
        .file
        .as_mut()
        .filter(|file| !theirs && word != file.added())
    else {
        return;
    };
    state.problem = file.change(word).map(|problem| (owner, problem));
    if file.added() == word {
        state.owner = word.map(|_| (owner, ResultOrder::issue()));
    }
    state.checked = None;
    state.known.clear();
    window.refresh();
}

/// The word that this editor added, and why its last change failed.
pub fn result<'a>(
    owner: EntityId,
    window: &Window,
    cx: &'a App,
) -> (Option<(ResultOrder, &'a str)>, Option<&'a str>) {
    let Some(state) = layer::get(window, cx).map(|layers| &layers.spelling) else {
        return (None, None);
    };
    let order = state
        .owner
        .filter(|(editor, _)| *editor == owner)
        .map(|(_, order)| order);
    let added = state.file.as_ref().and_then(File::added);
    let problem = state.problem.as_ref().filter(|problem| problem.0 == owner);
    let problem = problem.map(|problem| problem.1.as_str());
    (order.zip(added), problem)
}

pub fn can_add(window: &Window, cx: &App) -> Result<(), String> {
    let file = layer::get(window, cx).and_then(|layers| layers.spelling.file.as_ref());
    let error = file.ok_or("Open a campaign first.")?.error();
    error.map_or(Ok(()), |error| Err(error.to_owned()))
}

#[derive(Clone)]
pub struct Mark {
    pub range: Range<usize>,
    pub bounds: Bounds<Pixels>,
    pub cell: Option<Cell>,
}

/// The wrong words in view. A menu finds each of them, also one that has no line now.
#[derive(Default, Clone)]
pub struct Marks {
    found: Rc<RefCell<Vec<Mark>>>,
    hidden: bool,
}

impl Marks {
    pub fn hidden(&self, hidden: bool) -> Self {
        Self {
            found: self.found.clone(),
            hidden: self.hidden || hidden,
        }
    }

    pub fn find(&self, test: impl Fn(&Mark) -> bool) -> Option<Mark> {
        self.found.borrow().iter().find(|mark| test(mark)).cloned()
    }

    pub fn draw(
        &self,
        bounds: Bounds<Pixels>,
        range: Option<Range<usize>>,
        cell: Option<Cell>,
        window: &mut Window,
    ) {
        if bounds.is_empty() || bounds.intersect(&window.content_mask().bounds).is_empty() {
            return;
        }
        if !self.hidden {
            underline(bounds, window);
        }
        self.found.borrow_mut().extend(range.map(|range| Mark {
            range,
            bounds,
            cell,
        }));
    }
}

pub fn skipped(skip: &[Range<usize>], word: &Range<usize>) -> bool {
    let next = skip.partition_point(|part| part.end <= word.start);
    skip.get(next).is_some_and(|part| part.start < word.end)
}

/// The wrong words in view. It looks a little past both edges for words that wrap there.
pub fn check(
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
    if let Some(wake) = state.wake.take() {
        wake.request_repaint_after(EVERY);
    }
    let mut bad = Vec::new();
    spelling::words(&text[start..end], |range, word| {
        let range = start + range.start..start + range.end;
        if range.end <= visible.start || range.start >= visible.end || skip(&range) {
            return;
        }
        if state.known.len() >= 8192 {
            state.known.clear();
        }
        let ok = state.known.entry(word.to_owned()).or_insert_with(|| {
            spelling::accepted(word, |key| {
                state.names.contains(key)
                    || state.local_names.contains(key)
                    || state.file.as_ref().is_some_and(|file| file.contains(key))
            })
        });
        if !*ok {
            bad.push(range);
        }
    });
    bad
}

fn underline(bounds: Bounds<Pixels>, window: &mut Window) {
    let origin = point(bounds.left(), bounds.bottom() - XS);
    let style = gpui::UnderlineStyle {
        thickness: HAIRLINE_WIDTH,
        color: Some(colors().result.error),
        wavy: true,
    };
    window.paint_underline(origin, bounds.size.width, &style);
}
