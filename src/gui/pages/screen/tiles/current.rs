//! The Current section tile. It chooses, steps and opens the section of the session on the DM
//! screen: [`planner::section_act`] is the one way for its buttons, its list, the keys and Enter.
use super::super::tile::{Body, Room, View};
use super::super::{selected, shown, tabs, taken};
use super::section::{self, Reading};
use crate::gui::pages::sessions::{
    self,
    planner::{self, LiveIssue, LiveSection, Outline, SectionAct, Step},
};
use crate::gui::theme::{self, Density, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Kind, ShownGrid, TabKey};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled as _, Window};
use splat_content_ui::note_editor::history::BodyRevision;
use std::rc::Rc;

/// A step, with its icon, its name and its key.
const STEPS: [(Step, &str, &str, &str); 2] = [
    (
        Step::Previous,
        icons::PREVIOUS,
        "Previous section",
        "Ctrl+Shift+PageUp",
    ),
    (
        Step::Next,
        icons::NEXT,
        "Next section",
        "Ctrl+Shift+PageDown",
    ),
];
const OPEN: &str = "Open note";
/// In place of the words of the log when the grid already shows them.
const IN_ITS_TILE: &str = "The What happened tile has these words.";
const NO_TILE: &str = "This grid has no Current section tile. Choose Arrange to add one.";

/// The rows of the list. An open list keeps them, so a change of the note moves no row under the
/// DM: each act of a list of older words refuses.
#[derive(Clone)]
pub(super) struct List {
    outline: Rc<Outline>,
    at: Option<usize>,
    /// The other acts come first: the title line has no room for them.
    acts: bool,
}

pub(super) fn view(room: &mut Room) -> View {
    let section = match planner::live_section(room.root, room.cx) {
        Ok(section) => section,
        Err(issue) => {
            let way = match &issue {
                LiveIssue::Lost(outline) => {
                    let choose = room.id("sections-button");
                    let choose = kit::Button::secondary(choose, "Choose section");
                    let choose = choose.icon_after(icons::DOWN).density(Density::Read);
                    let menu = kit::MenuButton::new(room.id("sections"), choose);
                    let list = List {
                        outline: outline.clone(),
                        at: None,
                        acts: false,
                    };
                    Some(list.draw(room, menu))
                }
                LiveIssue::Note(planner::NO_NOTE) => None,
                LiveIssue::Note(_) => section::open_session(room),
            };
            return View::empty(issue.words(), way);
        }
    };
    let label = section.outline.label(section.at);
    let blank = section.words[section.body.clone()].trim().is_empty();
    let nothing = blank.then(|| {
        let words = section::nothing_yet(&label);
        kit::text(theme::Type::Body, colors().muted, words).into_any_element()
    });
    let log = section.outline.separate_log(room.root, section.at);
    let size = room.prose_size();
    let section_prose = |id, words| {
        let prose = kit::TileProse::new(id, words, size);
        match log.clone() {
            Some(part) => prose.leave_out(part, IN_ITS_TILE),
            None => prose,
        }
    };
    if room.arranging {
        if let Some(nothing) = nothing {
            return View::body(Body::Content(nothing));
        }
        let prose = section_prose(room.id("still"), section.words);
        return View::body(Body::Content(prose.still(section.body, false)));
    }
    let actions = actions(room, &section);
    let read_only =
        section::session_here(room.root, section::Access::Read).and_then(|(_, why)| why);
    let locked = read_only.filter(|_| section.outline.has_task(&section.body, log.as_ref()));
    let LiveSection {
        revision,
        scene,
        words,
        body,
        reminder,
        ..
    } = section;
    let content = if let Some(nothing) = nothing {
        nothing
    } else {
        let session = scene.session;
        let mut prose = section_prose(room.id(&format!("scene-{session}")), words);
        if let Some((note, label)) = room.root.app.sessions.gv_labeled_note(session)
            && let Some(file) = sessions::note::document(&room.root.app.campaigns, &note.path)
        {
            prose = prose.note(label, file);
        }
        let shown = room.root.pages.screen.task_targets.clone();
        let prose = prose.on_task_visible(move |at| {
            shown.borrow_mut().push((session, revision, at));
        });
        let prose = section::on_task(room, prose, read_only, move |root, act, cx| {
            section::tick_scene(root, session, revision, act, cx)
        });
        section::reader(room, Reading::Live(scene), prose, body)
    };
    let mut column = kit::v_flex().gap(theme::XS).child(content);
    if let Some(reminder) = reminder {
        column = column.child(kit::rule()).child(reminder);
    }
    let mut view = View::body(Body::Content(column.into_any_element()));
    view.actions = actions;
    if let Some(why) = locked {
        section::NoteState::TasksLocked(why).show(room, &mut view);
    }
    view
}

fn act(
    root: &mut SplatRoot,
    act: SectionAct,
    list: Option<BodyRevision>,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let done = planner::section_act(root, act, list, cx).map_err(str::to_owned);
    taken(root, done).is_some()
}

type Press = Rc<dyn Fn(&SectionAct, &mut Window, &mut gpui::App)>;

fn press(room: &Room, list: Option<BodyRevision>) -> Press {
    Rc::new(room.on(move |root, to: &SectionAct, _, cx| {
        act(root, *to, list, cx);
    }))
}

fn pressed(
    press: &Press,
    to: SectionAct,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let press = press.clone();
    move |_, window, cx| press(&to, window, cx)
}

/// The buttons of the title line. A tile with no room for them has their acts in the list.
fn actions(room: &mut Room, section: &LiveSection) -> Vec<AnyElement> {
    let (outline, at) = (&section.outline, section.at);
    let wide = room.spare >= super::super::tile::CONTROL * 4.;
    let button = kit::IconButton::new(room.id("sections-button"), icons::OUTLINE, "Sections");
    let button = button.hint("Choose a section of the session");
    let menu = kit::MenuButton::new(room.id("sections"), button);
    let list = List {
        outline: outline.clone(),
        at: Some(at),
        acts: !wide,
    };
    let list = list.draw(room, menu);
    if !wide {
        return vec![list];
    }
    let press = press(room, None);
    let [previous, next] = STEPS.map(|(step, icon, name, key)| {
        let button = kit::IconButton::new(room.id(name), icon, name);
        let button = match outline.step(at, step) {
            Ok(to) => button.hint(format!("{name}: “{}” ({key})", outline.label(to))),
            Err(why) => button.blocked(Some(why)),
        };
        let button = button.on_click(pressed(&press, SectionAct::Step(step)));
        button.into_any_element()
    });
    let open = kit::IconButton::new(room.id("open-note"), icons::OPEN_OUT, OPEN);
    let open = open.hint("Open the note in Session");
    let open = open.on_click(pressed(&press, SectionAct::Open));
    vec![previous, next, list, open.into_any_element()]
}

impl List {
    fn draw(self, room: &mut Room, menu: kit::MenuButton) -> AnyElement {
        let open = kit::menu::is_open(&room.id("sections"), room.window, room.cx);
        let kept = &mut room.state().kind.sections;
        let list = match kept.take().filter(|_| open) {
            Some(kept) => kept,
            None => self,
        };
        *kept = open.then(|| list.clone());
        let press = press(room, Some(list.outline.revision()));
        menu.items_when_open(move || list.items(&press))
            .into_any_element()
    }

    fn items(self, press: &Press) -> Vec<kit::MenuItem> {
        let Self { outline, at, acts } = self;
        let mut items = Vec::new();
        if let Some(at) = at.filter(|_| acts) {
            items.extend(STEPS.map(|(step, _, name, key)| {
                let why = outline.step(at, step).err();
                let item = kit::MenuItem::new(name).key(key).blocked(why);
                item.on_click(pressed(press, SectionAct::Step(step)))
            }));
            let open = kit::MenuItem::new(OPEN).key("Enter");
            items.push(open.on_click(pressed(press, SectionAct::Open)));
        }
        for (to, label) in outline.labels().enumerate() {
            let item = kit::MenuItem::keyed(format!("section-{to}"), label);
            let item = item.checked(at == Some(to));
            let item = match to == 0 && !items.is_empty() {
                true => item.rule_before(),
                false => item,
            };
            items.push(item.on_click(pressed(press, SectionAct::Take(to))));
        }
        items
    }
}

pub(super) fn key(root: &mut SplatRoot, key: &str, own: bool, cx: &mut Context<SplatRoot>) -> bool {
    let opens = key == "enter" && own;
    if opens {
        act(root, SectionAct::Open, None, cx);
    }
    opens
}

/// The tab with the section of play, and if it is in front of its tile. One in front comes first.
pub(crate) fn tab(root: &SplatRoot, grid: &ShownGrid) -> Option<(TabKey, bool)> {
    let is_reader = |kind: &Kind| *kind == Kind::CurrentScene;
    let mut fronts = grid.tiles().into_iter().filter_map(|(key, tile)| {
        let front = selected(root, &key, tile)?;
        is_reader(&front.kind).then(|| key.with(&front.id))
    });
    let front = fronts.next().map(|key| (key, true));
    front.or_else(|| Some((grid.first_tab(is_reader)?, false)))
}

/// Bring the tile with the section of play into view, with its tab in front.
pub(crate) fn reveal(
    root: &mut SplatRoot,
    tab: &TabKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let shown = tabs::show(root, tab, window, cx);
    if shown {
        root.pages.screen.grid(&tab.tile.grid).reveal = Some(tab.tile.tile.clone());
    }
    shown
}

/// **Show in play** on the Session page: the DM screen shows the section, or says how to.
pub(crate) fn show_section(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let shown = shown(root).filter(|_| root.app.page == crate::Page::Screen);
    let Some(grid) = shown else { return };
    match tab(root, &grid) {
        Some((tab, _)) => _ = reveal(root, &tab, window, cx),
        None => root.app.screen.acts.refuse(NO_TILE.to_owned()),
    }
}

/// The keys of a step. The tile comes into view with its new section, and the keyboard stays.
pub(crate) fn step(
    root: &mut SplatRoot,
    grid: &ShownGrid,
    step: Step,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some((tab, front)) = tab(root, grid) else {
        root.app.screen.acts.refuse(NO_TILE.to_owned());
        return;
    };
    // An input method that still composes a word holds its tab, and the section with it.
    let stays = !front && !tabs::can_leave(root, &tab.tile, window, cx);
    if !stays && act(root, SectionAct::Step(step), None, cx) {
        reveal(root, &tab, window, cx);
    }
}
