//! The spelling of the words in view, with the campaign's own words and names.
use super::layer;
use crate::design::ResultOrder;
use crate::gui::theme::{HAIRLINE_WIDTH, XS, colors};
use gpui::{App, Bounds, EntityId, Pixels, Window, point};
use splat_content_ui::note_editor::table::Cell;
use splat_content_ui::spelling::{self, File};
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
    wake: Option<crate::state_context::Waker>,
    campaign_name: Option<String>,
    local_names: HashSet<String>,
    revisions: Option<(crate::design::memo::Revision, crate::design::memo::Revision)>,
    index: Option<u64>,
    names: spelling::Vocabulary,
    known: HashMap<String, bool>,
    owner: Option<(EntityId, ResultOrder)>,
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
        state.wake = Some(root.ctx.waker());
        if state.checked.is_none_or(|at| at.elapsed() >= EVERY) {
            state.checked = Some(Instant::now());
            if file.follow(path) {
                state.known.clear();
            }
        }
    }
    let (linked, _, hand) = app.party.glance_revisions();
    let members = Some((linked, hand));
    let name = campaign.as_ref().map(|c| &c.name);
    if state.revisions != members || state.campaign_name.as_ref() != name {
        state.campaign_name = name.cloned();
        state.local_names.clear();
        let linked = app.party.reader.members.iter().map(|member| &member.name);
        let by_hand = app.party.by_hand.members().iter();
        for name in linked
            .chain(by_hand.map(|member| &member.facts.name))
            .chain(name)
        {
            spelling::words(name, |_, word| {
                state.local_names.insert(spelling::key(word));
            });
        }
        state.revisions = members;
        state.known.clear();
    }
    let index = app.lookup.index();
    let index = index.filter(|index| index.campaign.as_ref().map(|c| &c.path) == path);
    let generation = index.as_ref().map(|i| i.generation());
    if state.index != generation {
        state.names = index.map(|i| i.spelling.clone()).unwrap_or_default();
        state.index = generation;
        state.known.clear();
    }
}

/// Adds a word to the campaign's words. `None` takes back the word that this editor added.
pub(super) fn change(owner: EntityId, word: Option<&str>, window: &mut Window, cx: &mut App) {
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
pub(super) fn result<'a>(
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

pub(super) fn can_add(window: &Window, cx: &App) -> Result<(), String> {
    let file = layer::get(window, cx).and_then(|layers| layers.spelling.file.as_ref());
    let error = file.ok_or("Open a campaign first.")?.error();
    error.map_or(Ok(()), |error| Err(error.to_owned()))
}

#[derive(Clone)]
pub(super) struct Mark {
    pub range: Range<usize>,
    pub bounds: Bounds<Pixels>,
    pub cell: Option<Cell>,
}

/// The wrong words in view. A menu finds each of them, also one that has no line now.
#[derive(Default, Clone)]
pub(crate) struct Marks {
    found: Rc<RefCell<Vec<Mark>>>,
    hidden: bool,
}

impl Marks {
    pub(super) fn hidden(&self, hidden: bool) -> Self {
        Self {
            found: self.found.clone(),
            hidden: self.hidden || hidden,
        }
    }

    pub(super) fn find(&self, test: impl Fn(&Mark) -> bool) -> Option<Mark> {
        self.found.borrow().iter().find(|mark| test(mark)).cloned()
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

pub(super) fn skipped(skip: &[Range<usize>], word: &Range<usize>) -> bool {
    let next = skip.partition_point(|part| part.end <= word.start);
    skip.get(next).is_some_and(|part| part.start < word.end)
}

/// The wrong words in view. It looks a little past both edges for words that wrap there.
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
