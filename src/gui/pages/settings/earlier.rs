//! Earlier versions: a search over what Splat replaced or removed, and a reader that shows one
//! version beside the file as it is now.
use crate::{
    SettingsTab,
    design::acts::{Acts, Redo},
    earlier::{self as data, Now, Owner, Owners, Place, Read, Words},
    gui::{
        SplatRoot, icons,
        kit::{self, Button, IconButton, Message, Tone},
        theme::{Density, L, S, Type, XS, colors},
    },
    lookup::ContentIndex,
};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div, px,
};
use splat_campaign::history::{DAYS, Find, History, Id, Version, Why};
use splat_content::{content::is_note_file, file_fault::FileFault};
use splat_design::frame_clock;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::Duration,
};
use uuid::Uuid;

const SEARCH: &str = "earlier-search";
const LIST_MIN: Pixels = px(220.0);
/// A wider page shows more of each line that went.
const LIST_NATURAL: std::ops::Range<Pixels> = px(240.0)..px(440.0);
const LIST_SHARE: f32 = 0.28;
const LIST_MAX: Pixels = px(560.0);
const TWO_COLUMNS_FROM: Pixels = px(720.0);
/// The DM can change the file in another program while both versions show.
const LOOK_AGAIN: f64 = 2.0;

/// What the rows answer: the words of the search, the one file, how many versions Splat kept
/// before, and the folders that it knew.
type Question = (String, Option<PathBuf>, u64, Owners);

type Found = Result<Vec<Place>, FileFault>;

#[derive(Default)]
pub(crate) struct State {
    search: String,
    /// The menu of this file opened the page.
    only: Option<PathBuf>,
    keys: kit::KeyList,
    places: Rc<Vec<Place>>,
    index: kit::KeptIndex,
    answered: Option<Question>,
    finding: Option<(Question, Receiver<Found>)>,
    fault: Option<String>,
    /// What the DM reads: the key of its place, and its version. Only `go` and a new search set it.
    open: Option<(SharedString, Id)>,
    /// Where that is in `places`.
    at: (usize, usize),
    /// In a narrow page the reader has the place of the list.
    narrow: bool,
    reads: bool,
    read: Option<Rc<Read>>,
    reading: Option<Receiver<Read>>,
    looked: f64,
    copied: Option<kit::Copied<Id>>,
    focus: bool,
    pub(crate) acts: Acts<SplatRoot>,
}

impl State {
    fn place(&self) -> Option<&Place> {
        self.places.get(self.at.0)
    }

    /// The open version, and its number among those of its place.
    fn version(&self) -> Option<(&Version, usize)> {
        let at = self.at.1;
        Some((self.place()?.versions.get(at)?, at))
    }

    fn set_places(&mut self, places: Vec<Place>) {
        self.places = Rc::new(places);
        self.index.of(&self.places, |places| {
            let keys = places.iter().map(|place| Some(place.key.clone()));
            keys.collect()
        });
        let (row, version) = self.find_open();
        self.go(row, version);
    }

    /// The DM reads this version until a move, another search or its end. It stays when Splat keeps
    /// a version of another file, and while a fault shows no row.
    fn go(&mut self, row: usize, version: usize) {
        self.at = (row, version);
        let open = self.place().zip(self.version());
        let open = open.map(|(place, (version, _))| (place.key.clone(), version.id));
        self.open = open.or(self.open.take());
    }

    /// A file with a new name can have another row. Its versions keep their ids. A version that went
    /// gives its place to the newest one of its file, else of the first row.
    fn find_open(&self) -> (usize, usize) {
        let Some((key, open)) = &self.open else {
            return (0, 0);
        };
        let at = |row: usize| {
            let mut versions = self.places.get(row)?.versions.iter();
            Some((row, versions.position(|version| version.id == *open)?))
        };
        let row = self.index.row_of(key);
        let found = row.and_then(at);
        let found = found.or_else(|| (0..self.places.len()).find_map(at));
        found.unwrap_or((row.unwrap_or(0), 0))
    }

    /// The reader shows this place, and so the results of its file.
    pub(crate) fn shows(&self, place: &str) -> bool {
        let here = self.place().is_some_and(|open| open.key == place);
        here && (self.reads || !self.narrow)
    }

    /// Read the file again now.
    pub(super) fn look_again(&mut self) {
        self.looked = f64::MIN;
    }

    fn question(&self, history: &History, app: &crate::Splat) -> Question {
        let (search, only) = (self.search.clone(), self.only.clone());
        (search, only, history.changes(), Owners::now(app))
    }

    /// Another search starts at its newest version.
    fn search(&mut self, words: String) {
        self.search = words;
        (self.open, self.at) = (None, (0, 0));
    }

    /// The rows of another file, or of all files. The ones from before are not its rows.
    fn scope(&mut self, only: Option<PathBuf>) {
        self.only = only;
        self.search(String::new());
        self.ask_again();
        self.set_places(Vec::new());
    }

    /// Another note can have the same path now.
    fn ask_again(&mut self) {
        (self.answered, self.finding) = (None, None);
    }

    /// No search or read still has to answer.
    #[cfg(test)]
    pub(super) fn at_rest(&self, root: &SplatRoot) -> bool {
        let history = root.app.recovery.history.as_ref().unwrap();
        let question = self.question(history, &root.app);
        let read = self.read.as_ref().map(|read| read.version);
        self.answered == Some(question)
            && self.finding.is_none()
            && self.reading.is_none()
            && read == self.version().map(|(version, _)| version.id)
    }

    /// The open place keeps its version.
    fn show(&mut self, place: &SharedString) {
        if let Some(row) = self.index.row_of(place) {
            let version = if row == self.at.0 { self.at.1 } else { 0 };
            self.go(row, version);
        }
        self.reads = true;
    }

    fn step(&mut self, to: Option<Id>) {
        let versions = self.place().map(|place| place.versions.iter());
        if let Some(at) = versions.and_then(|mut all| all.position(|own| Some(own.id) == to)) {
            self.go(self.at.0, at);
        }
    }
}

/// The versions of one file, from a menu of that file.
pub(crate) fn open_file(root: &mut SplatRoot, path: &Path) {
    root.app
        .open_tab(crate::PageTab::Settings(SettingsTab::Earlier));
    let state = &mut root.pages.settings.earlier;
    state.scope(Some(path.to_owned()));
    (state.reads, state.focus) = (true, true);
}

pub(super) fn poll(root: &mut SplatRoot) {
    let here =
        root.app.page == crate::Page::Settings && root.app.settings_tab == SettingsTab::Earlier;
    let state = &mut root.pages.settings.earlier;
    let Some(history) = root.app.recovery.history.clone().filter(|_| here) else {
        // The next visit asks and reads again.
        (state.read, state.reading) = (None, None);
        state.ask_again();
        return;
    };
    let question = state.question(&history, &root.app);
    let asked = state.finding.as_ref().map(|(asked, _)| asked);
    if asked.or(state.answered.as_ref()) != Some(&question) {
        let (history, only, owners) = (history.clone(), question.1.clone(), question.3.clone());
        let terms: Vec<_> = terms(&state.search).collect();
        let index = root.app.lookup.index();
        let found = root.ctx.background(move || {
            let find = |path: &str, lost: &str| data::find(&terms, path, lost);
            let find: Option<Find<'_>> = (!terms.is_empty()).then_some(&find);
            let only = only.as_deref();
            let same = |other: &Path| only.is_some_and(|file| owners.one_note(file, other));
            let mut found = history.list(only.map(|file| (file, &same as _)), find)?;
            if let Some((file, index)) = only.zip(index) {
                let now = |note| index.checked()?.find_on_disk(note, file);
                data::drop_moved(&mut found, file, |note| now(note).ok().flatten());
            }
            Ok(data::places(found, &owners))
        });
        state.finding = Some((question, found));
    }
    if let Some((question, found)) = state.finding.take() {
        match found.try_recv() {
            Err(TryRecvError::Empty) => state.finding = Some((question, found)),
            answer => {
                state.answered = Some(question);
                let found = match answer {
                    Ok(found) => found.map_err(|fault| fault.message()),
                    Err(_) => Err("The search stopped. Try again.".to_owned()),
                };
                state.fault = found.as_ref().err().cloned();
                state.set_places(found.unwrap_or_default());
            }
        }
    }
    look(root, &history);
}

fn terms(search: &str) -> impl Iterator<Item = String> {
    search.split_whitespace().map(str::to_owned)
}

/// The file that has the id of this version's note now: another program can rename it.
fn elsewhere(root: &SplatRoot, version: &Version) -> Option<PathBuf> {
    let (note, app) = (version.note?, &root.app);
    let session = app.sessions.gv_notes().iter().find(|own| own.id == note);
    let path = match session {
        Some(session) => session.path.clone(),
        None => app.lookup.index()?.path_with_id(note)?,
    };
    let other = path != version.path && Owners::now(app).one_note(&path, &version.path);
    other.then_some(path)
}

/// Read the open version and the file as it is now.
fn look(root: &mut SplatRoot, history: &History) {
    let state = &mut root.pages.settings.earlier;
    if let Some(read) = &state.reading {
        match read.try_recv() {
            Err(TryRecvError::Empty) => return,
            answer => {
                state.reading = None;
                // The same words keep the place of the comparison.
                if let Ok(read) = answer {
                    state.read = Some(Rc::new(read));
                }
            }
        }
    }
    let Some((version, _)) = state.version() else {
        state.read = None;
        return;
    };
    let now = frame_clock::now();
    let same = state
        .read
        .as_ref()
        .is_some_and(|read| read.version == version.id);
    let left = state.looked + LOOK_AGAIN - now;
    if same && left > 0. {
        root.ctx
            .request_repaint_after(Duration::from_secs_f64(left));
        return;
    }
    let (history, version) = (history.clone(), version.clone());
    let elsewhere = elsewhere(root, &version);
    let read = root
        .ctx
        .background(move || data::read(&history, &version, elsewhere.as_deref()));
    let state = &mut root.pages.settings.earlier;
    (state.looked, state.reading) = (now, Some(read));
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let width = root.page_width(window, cx);
    let narrow = width < TWO_COLUMNS_FROM;
    let history = root.app.recovery.history.clone();
    let state = &mut root.pages.settings.earlier;
    state.narrow = narrow;
    let open = state.place().map(|place| place.key.clone());
    state.acts.open(open.unwrap_or_default());
    let mut notices = Vec::new();
    let kept = history.as_ref().and_then(History::fault);
    let kept = kept.map(|fault| fault.message());
    // One cause has one message.
    if let Some(words) = kept.or_else(|| state.fault.clone()) {
        let mut message = Message::new(Tone::Error, words);
        if state.fault.is_some() {
            let again = Button::secondary("earlier-again", "Try again");
            message = message.action(again.on_click(kit::clicked(cx, |root| {
                root.pages.settings.earlier.ask_again();
            })));
        }
        notices.push(message);
    }
    if let Some(path) = history.as_ref().and_then(History::set_aside) {
        let words = format!(
            "Splat could not read the earlier versions from before. They are in {}.",
            path.display()
        );
        notices.push(Message::new(Tone::Warning, words));
    }
    let help = format!(
        "When a save or a delete takes words away, Splat keeps the version from before for {DAYS} days, on this computer only."
    );
    let all = state.only.is_none() && state.search.trim().is_empty();
    let none = all && state.places.is_empty();
    let mut purpose = None;
    let body = if none {
        let empty = state.answered.is_some() && state.fault.is_none();
        let title = "No earlier versions yet";
        let empty =
            empty.then(|| kit::empty_state(icons::TRACKER_HISTORY, title, help, None::<gpui::Div>));
        kit::scroll_column("earlier-none", kit::v_flex().children(empty)).into_any_element()
    } else if narrow {
        match state.reads && state.place().is_some() {
            true => reader(root, true, cx),
            false => {
                purpose = Some(kit::help(help).pb(S));
                list(root, true, cx)
            }
        }
    } else {
        purpose = Some(kit::secondary_text(help).pb(S));
        let list = list(root, false, cx);
        let natural = (width * LIST_SHARE).clamp(LIST_NATURAL.start, LIST_NATURAL.end);
        let size = kit::EdgeColumn::list(kit::edge::EARLIER, natural, LIST_MIN..LIST_MAX);
        let reader = kit::pane_step::reader(div().size_full().child(reader(root, false, cx)));
        kit::ListDetail::new("earlier-columns", size, list)
            .detail(reader)
            .into_any_element()
    };
    let notices = (!notices.is_empty()).then(|| kit::v_flex().gap(S).pb(S).children(notices));
    kit::v_flex()
        .size_full()
        .pt(S)
        .children(purpose)
        .children(notices)
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

fn list(root: &mut SplatRoot, narrow: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let state = &mut root.pages.settings.earlier;
    let places = state.places.clone();
    let index = state.index.of(&places, |_| Vec::new());
    let count = places.len();
    let open = state.place().map(|place| place.key.clone());
    let keys = kit::Keys::new(
        count,
        state.keys.page(Density::Glance.row(), 10),
        |root: &mut SplatRoot| &mut root.pages.settings.earlier.keys,
        move |_| Rc::clone(&index),
        {
            let places = places.clone();
            move |root: &mut SplatRoot, at, _, cx| {
                let Some(place) = places.get(at) else {
                    return false;
                };
                root.pages.settings.earlier.show(&place.key);
                cx.notify();
                true
            }
        },
    )
    .open_words("Read the earlier version")
    .start_at(open.clone().filter(|_| !narrow))
    .with_reader(!narrow, |_| true);
    let words = state.search.clone();
    let focus = std::mem::take(&mut state.focus);
    let field = kit::TextField::search_for(
        SEARCH,
        words.clone(),
        "Search earlier versions",
        "Words or a file name",
        cx,
        |root, words: &str| {
            root.pages.settings.earlier.search(words.to_owned());
        },
    )
    .focus(focus)
    .clearable("earlier-search-clear", "Clear search");
    let field = keys.field(field, cx);
    let only = root.pages.settings.earlier.only.as_deref();
    let only = only.map(data::name_of);
    let scope = only.as_ref().map(|name| {
        let all = Button::quiet("earlier-all", "Show all files");
        let all = all.on_click(kit::clicked(cx, |root| {
            let state = &mut root.pages.settings.earlier;
            let words = std::mem::take(&mut state.search);
            state.scope(None);
            state.search = words;
            (state.reads, state.focus) = (false, true);
        }));
        kit::wrapping_row()
            .justify_between()
            .gap_x(S)
            .pb(S)
            .child(kit::secondary_text(format!("Only {name}")).min_w_0())
            .child(all)
    });
    let body = if count == 0 {
        let state = &root.pages.settings.earlier;
        match state.finding.is_some() || state.fault.is_some() {
            true => div().into_any_element(),
            false => match only.filter(|_| words.trim().is_empty()) {
                Some(name) => {
                    kit::help(format!("Splat has no earlier version of {name}.")).into_any_element()
                }
                None => kit::NoMatches::new(SEARCH, "earlier versions", &words).into_any_element(),
            },
        }
    } else {
        let terms: Rc<[String]> = terms(&words).collect();
        let bound = keys.clone();
        let rows = kit::virtual_list::visible_rows(cx, move |_: &mut SplatRoot, at, _, cx| {
            let place = places.get(at)?;
            let selected = !narrow && open.as_ref() == Some(&place.key);
            let version = place.versions.first()?;
            let line = match version.line.as_str() {
                "" => "No text",
                line => line,
            };
            let when = data::when(version.at);
            let label = match version.why {
                Why::Replaced => format!("{when} · "),
                Why::Deleted => format!("Deleted {when} · "),
            };
            let name = place.name();
            let id = gpui::ElementId::Name(format!("earlier-row:{}", place.key).into());
            let muted = colors().muted;
            let title = kit::list::title(name.clone(), selected, &terms);
            let detail =
                kit::text::match_line(Type::Small, muted, &label, line, version.mark.clone());
            Some(
                kit::Row::new(id, format!("{name} · {label}{line}"))
                    .height(Density::Glance.row())
                    .selected(selected)
                    .bind(&bound, at, cx.weak_entity())
                    .child(kit::list::two_lines(title, detail)),
            )
        });
        keys.fill("earlier-list", "Earlier versions", root, rows, cx)
    };
    kit::Pane::new("earlier-list-pane")
        .fixed()
        .header(kit::v_flex().child(field.pb(S)).children(scope))
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

/// Splat puts a file back into the open campaign or a package, and into no other folder.
fn home_of(app: &crate::Splat, owners: &Owners, path: &Path) -> Result<(PathBuf, Owner), String> {
    let none = "No open campaign or package has this folder. Copy this version.";
    let (root, owner) = owners.near(path).cloned().ok_or(none)?;
    match owner {
        Owner::Campaign(id) if app.campaigns.active_id() != Some(id) => {
            let name = app.campaigns.campaign(id).map(|owner| &*owner.name);
            let name = name.unwrap_or("its campaign");
            Err(format!("Open {name} first. The file belongs to it."))
        }
        _ => Ok((root, owner)),
    }
}

/// The notes and the folders as the disk has them. Another program can change them between the
/// press, its Undo and its Redo.
fn index_now(app: &crate::Splat) -> Result<Arc<ContentIndex>, String> {
    let index = app.lookup.index();
    index
        .ok_or("The campaign’s notes are still loading.")?
        .checked()
}

fn may_write(app: &crate::Splat, index: &ContentIndex, path: &Path) -> Result<(), String> {
    let (root, owner) = home_of(app, &Owners::with(app, Some(index)), path)?;
    if !root.is_dir() {
        return Err(format!("Cannot find the folder {}.", root.display()));
    }
    let open = app.campaigns.active_campaign();
    match open.filter(|_| matches!(owner, Owner::Campaign(_))) {
        Some(open) => open.files_in(&root).check_files([path]),
        None => {
            let note = path.strip_prefix(&root).unwrap_or(path);
            splat_content::content::check_package_note(&root, &note.to_string_lossy())
        }
    }
}

fn put_back(root: &mut SplatRoot, place: SharedString, version: &Version) {
    let Some(history) = root.app.recovery.history.clone() else {
        return;
    };
    let name = version.path.file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    let act = data::note_in(&history, version).and_then(|note| {
        free(&root.app, note, version)?;
        Ok((note, data::put_back(&history, version)?))
    });
    // An Undo keeps this version again, so the history can give it another row.
    let (note, mut act) = match act {
        Ok(act) => act,
        Err(why) => return refuse(root, why),
    };
    changed(root);
    let acts = &mut root.pages.settings.earlier.acts;
    let (words, label) = (format!("{name} is back."), format!("Undo put back {name}"));
    let (version, mut back) = (version.clone(), true);
    // The history has the words that this Undo takes out.
    acts.swap(place, words, label, Redo::NoWords, move |root| {
        match back {
            true => may_write(&root.app, &*index_now(&root.app)?, &version.path)?,
            false => free(&root.app, note, &version)?,
        }
        act.swap()?;
        back = !back;
        changed(root);
        Ok(())
    });
}

/// The path is in the open campaign or a package, and no other file has the note of this version.
/// Two files with one id stop each other, and another program can rename a file at any time.
fn free(app: &crate::Splat, note: Option<Uuid>, version: &Version) -> Result<(), String> {
    let index = index_now(app)?;
    may_write(app, &index, &version.path)?;
    let Some(note) = note else {
        return Ok(());
    };
    match index.find_on_disk(note, &version.path)? {
        Some(path) => Err(format!("This note is now in {}.", path.display())),
        None => Ok(()),
    }
}

/// The file is not what the reader shows.
fn refuse(root: &mut SplatRoot, why: String) {
    changed(root);
    root.pages.settings.earlier.acts.refuse(why);
}

/// Each page reads the campaign's files again, and so does the reader here.
fn changed(root: &mut SplatRoot) {
    root.app.check_files();
    root.pages.settings.earlier.look_again();
}

fn reader(root: &mut SplatRoot, narrow: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let state = &root.pages.settings.earlier;
    let back = narrow.then(|| {
        let back = Button::quiet("earlier-back", "Earlier versions")
            .name("All earlier versions")
            .icon(icons::HISTORY_BACK)
            .on_click(kit::clicked(cx, |root| {
                root.pages.settings.earlier.reads = false;
            }));
        kit::button::flush_toolbar(back)
    });
    let Some((place, (version, at))) = state.place().zip(state.version()) else {
        return div().into_any_element();
    };
    let count = place.versions.len();
    let read = state.read.clone().filter(|read| read.version == version.id);
    let (text, now) = match &read {
        Some(read) => (Some(&read.words), Some(&read.now)),
        None => (None, None),
    };
    // Another program can give the note a new name.
    let file = match now {
        Some(Now::Words(path, _)) => path.clone(),
        _ => place.path.clone(),
    };
    let name = place.name_at(&file);
    let home = place.home(&file, root.app.campaigns.all());
    let copy = match text {
        Some(Words::Text(words) | Words::TooMany(words)) => {
            let (id, words) = (version.id, words.clone());
            let copied = state.copied.as_ref().and_then(kit::Copied::owner);
            let copy = Button::secondary("earlier-copy", "Copy this version")
                .copied(copied == Some(&id))
                .on_click(cx.listener(move |root, _, window, cx| {
                    let copied = kit::Copied::write(id, words.to_string(), window, cx);
                    root.pages.settings.earlier.copied = Some(copied);
                    cx.notify();
                }));
            Some(copy)
        }
        _ => None,
    };
    let open = root
        .app
        .campaigns
        .active_campaign()
        .filter(|_| matches!(now, Some(Now::Words(..))) && is_note_file(&file));
    let path = open.and_then(|open| {
        let path = file.strip_prefix(&open.path).ok()?;
        Some(path.to_string_lossy().into_owned())
    });
    let open = path.map(|path| {
        let press = kit::clicked(cx, move |root| {
            crate::gui::pages::world::panes::open_note(root, &path);
        });
        Button::quiet("earlier-open", "Open in Lookup").on_click(press)
    });
    let put = match now {
        Some(Now::Gone) => {
            let (place, version) = (place.key.clone(), version.clone());
            let put = Button::secondary("earlier-put-back", "Put the file back")
                .hint(format!("Put this version at {}", version.path.display()))
                .blocked(home_of(&root.app, &Owners::now(&root.app), &version.path).err())
                .on_click(kit::clicked(cx, move |root| {
                    put_back(root, place.clone(), &version);
                }));
            Some(put)
        }
        _ => None,
    };
    let step = |id, icon, name: &'static str, to: Option<&Version>, end: &'static str| {
        let to = to.map(|version| version.id);
        IconButton::new(id, icon, name)
            .blocked(to.is_none().then_some(end))
            .on_click(kit::clicked(cx, move |root| {
                root.pages.settings.earlier.step(to);
            }))
    };
    let act = match version.why {
        Why::Replaced => "Replaced",
        Why::Deleted => "Deleted",
    };
    let when = format!("{act} {}", data::when(version.at));
    let older = place.versions.get(at + 1);
    let newer = at.checked_sub(1).and_then(|at| place.versions.get(at));
    let steps = (count > 1).then(|| {
        kit::h_flex()
            .gap(XS)
            .child(step(
                "earlier-older",
                icons::PREVIOUS,
                "Older version",
                older,
                "This is the oldest version.",
            ))
            .child(kit::secondary_text(format!(
                "Version {} of {count}",
                count - at
            )))
            .child(step(
                "earlier-newer",
                icons::NEXT,
                "Newer version",
                newer,
                "This is the newest version that Splat replaced.",
            ))
    });
    let title = kit::heading(Type::Heading, name.clone(), true)
        .pb_0()
        .min_w_0();
    let facts = kit::wrapping_row()
        .gap_x(L)
        .child(kit::body_text(when))
        .children(steps);
    let header = kit::v_flex()
        .gap(XS)
        .pb(S)
        .child(title)
        .child(kit::text::path_line(Type::Small, colors().muted, home))
        .child(facts)
        .child(kit::button::flush_line(
            copy.into_iter().chain(put).chain(open),
        ));
    let body = match (text, now) {
        (None, _) | (_, None) => div().into_any_element(),
        (Some(Words::Unread(why)), _) => Message::new(Tone::Error, why.clone()).into_any_element(),
        (Some(Words::NoText), _) => {
            kit::help("This version has no text to show.").into_any_element()
        }
        (Some(Words::TooMany(_)), _) => {
            kit::help("This version is too long to show here. Copy it to read it.")
                .into_any_element()
        }
        (Some(Words::Text(words)), Some(Now::Words(_, now))) => {
            let id = SharedString::from(format!("earlier-compare-{}", version.id.row));
            kit::DraftComparison::new(gpui::ElementId::Name(id), words.clone(), now.clone())
                .headings(["Earlier version", "In the file now"])
                .source()
                .into_any_element()
        }
        (Some(Words::Text(words)), Some(now)) => {
            let note = match now {
                Now::Gone => Some("This file is not there now.".to_owned()),
                Now::Alone(why) => Some(why.clone()),
                Now::Draft | Now::Words(..) => None,
            };
            let id = SharedString::from(format!("earlier-words-{}", version.id.row));
            let words = kit::text(Type::Mono, colors().text, words.clone());
            let text = kit::scroll_column(gpui::ElementId::Name(id), words);
            kit::v_flex()
                .size_full()
                .gap(S)
                .children(note.map(kit::secondary_text))
                .child(div().flex_1().min_h_0().child(text))
                .into_any_element()
        }
    };
    let results = kit::acts(
        "earlier",
        state.acts.shown(|place| state.shows(place)),
        cx,
        |root| root,
        |root| &mut root.pages.settings.earlier.acts,
    );
    let pane = kit::Pane::editor("earlier-reader", header, body).reads(name);
    kit::v_flex()
        .size_full()
        .children(back)
        .child(div().flex_1().min_h_0().child(pane.messages(results)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the history has: each version's number and the name of its file, the newest one last.
    /// No file has an id, so a new name gives it another row.
    type Kept = Vec<(i64, &'static str)>;

    fn answer(kept: &Kept) -> Vec<Place> {
        let version = |&(at, name): &(i64, &str)| Version {
            id: Id {
                row: at,
                print: [0; 32],
            },
            at,
            path: Path::new("/").join(name),
            draft: String::new(),
            note: None,
            why: Why::Replaced,
            size: 1,
            line: String::new(),
            mark: 0..0,
        };
        data::places(kept.iter().rev().map(version).collect(), &Owners::default())
    }

    /// Every order of four events. Only the DM, or a version that goes, changes what is open.
    #[test]
    fn no_answer_changes_what_the_dm_reads() {
        const EVENTS: usize = 10;
        const STEPS: u32 = 4;
        for order in 0..EVENTS.pow(STEPS) {
            let mut kept: Kept = vec![(1, "A"), (2, "B"), (3, "A"), (4, "C"), (5, "B")];
            let mut state = State::default();
            state.set_places(answer(&kept));
            // The version that the DM reads, and the last name of its file that the page showed.
            // A new search has none until its answer.
            let mut reads = Some((5, "B"));
            for step in 0..STEPS {
                let event = order / EVENTS.pow(step) % EVENTS;
                let new = 10 + i64::from(step);
                let mut fault = false;
                let name_of =
                    |kept: &Kept, id| kept.iter().find(|(at, _)| *at == id).map(|own| own.1);
                let newest = kept[kept.len() - 1];
                let (id, known) = reads.unwrap_or(newest);
                let file = name_of(&kept, id).unwrap_or(known);
                match event {
                    0 => kept.push((new, "C")),
                    // A save of the open file.
                    1 => kept.push((new, file)),
                    // The open file gets another name, or its old one. Another file can take the
                    // name that it had.
                    2 | 3 => {
                        let to = if file == "D" { "A" } else { "D" };
                        if kept.iter().all(|(_, name)| *name != to) {
                            for (_, name) in kept.iter_mut().filter(|(_, name)| *name == file) {
                                *name = to;
                            }
                            if event == 3 {
                                kept.push((new, file));
                            }
                        }
                    }
                    4 => fault = true,
                    // The oldest version has its 30 days.
                    5 if kept.len() > 1 => {
                        kept.remove(0);
                    }
                    // The open version goes.
                    6 if kept.len() > 1 => kept.retain(|(at, _)| *at != id),
                    7 => {
                        // The DM opens the last row. The open one keeps its version.
                        if let Some(last) = state.places.last().cloned() {
                            let open = state.place().filter(|open| open.key == last.key);
                            let open = open.and(state.version()).map(|(version, _)| version.id);
                            reads = Some((open.unwrap_or(last.versions[0].id).row, ""));
                            state.show(&last.key);
                        }
                    }
                    8 => {
                        // The DM goes to the older version.
                        let at = state.version().map_or(0, |(_, at)| at + 1);
                        let older = state.place().and_then(|open| open.versions.get(at));
                        if let Some(older) = older.map(|version| version.id) {
                            reads = Some((older.row, ""));
                            state.step(Some(older));
                        }
                    }
                    9 => {
                        reads = None;
                        state.search("Another".to_owned());
                    }
                    _ => {}
                }
                if event < 7 {
                    state.set_places(if fault { Vec::new() } else { answer(&kept) });
                }
                let shown = state.version().map(|(version, _)| version.id.row);
                if state.places.is_empty() {
                    assert_eq!(shown, None);
                    // The version can go while no row shows.
                    continue;
                }
                // A new search starts at the first row. So does a file with no version.
                let first = kept[kept.len() - 1];
                let now = match reads {
                    None => first,
                    Some((id, known)) => match name_of(&kept, id) {
                        Some(name) => (id, name),
                        None => *kept
                            .iter()
                            .rev()
                            .find(|(_, name)| *name == known)
                            .unwrap_or(&first),
                    },
                };
                // The rows from before the search stay until its answer.
                if event != 9 {
                    reads = reads.or((event < 7).then_some(now)).map(|_| now);
                }
                assert_eq!(shown, Some(now.0), "{order}: step {step}, {kept:?}");
            }
        }
    }
}
