//! The Current section tile. It chooses, steps and opens the section of the session on the DM
//! screen: [`planner::section_act`] is the one way for its buttons, its list, the keys and Enter.
use super::super::tile::{Body, Room, View};
use super::super::{current_tab, tabs, taken};
use super::section::{self, Reading};
use crate::gui::pages::sessions::{
    self,
    planner::{self, LiveIssue, LiveSection, Outline, SectionAct, Step},
};
use crate::gui::theme::{self, Density, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Kind, ShownGrid, TabKey};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled as _, Window};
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
const NO_TILE: &str = "This grid has no Current section tile.";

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
                    Some(list(&press(room), menu, outline, None, false))
                }
                LiveIssue::NoSession | LiveIssue::Note(_) => section::open_session(room),
            };
            return View::empty(issue.words(), way);
        }
    };
    if room.arranging {
        return View::body(Body::Content(room.preview(&section.words[section.body])));
    }
    let actions = actions(room, &section);
    let label = section.outline.label(section.at);
    let LiveSection {
        revision,
        scene,
        words,
        body,
        reminder,
        ..
    } = section;
    let content = if words[body.clone()].trim().is_empty() {
        let nothing = format!("Nothing under “{label}” yet.");
        kit::text(theme::Type::Body, colors().muted, nothing).into_any_element()
    } else {
        let session = scene.session;
        let mut prose = kit::TileProse::new(room.id(&format!("scene-{session}")), words);
        if let Some(note) = room.root.app.sessions.gv_note_of(session)
            && let Some(file) = sessions::note::document(&room.root.app.campaigns, &note.path)
        {
            prose = prose.note(note.label(), file);
        }
        let prose = section::on_task(room, prose, move |root, act, cx| {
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
    view
}

fn act(root: &mut SplatRoot, act: SectionAct, cx: &mut Context<SplatRoot>) -> bool {
    let done = planner::section_act(root, act, cx).map_err(str::to_owned);
    taken(root, done).is_some()
}

type Press = Rc<dyn Fn(&SectionAct, &mut Window, &mut gpui::App)>;

fn press(room: &Room) -> Press {
    Rc::new(room.on(|root, to: &SectionAct, _, cx| {
        act(root, *to, cx);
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
fn actions(room: &Room, section: &LiveSection) -> Vec<AnyElement> {
    let (outline, at) = (&section.outline, section.at);
    let wide = room.spare >= super::super::tile::CONTROL * 4.;
    let button = kit::IconButton::new(room.id("sections-button"), icons::OUTLINE, "Sections");
    let button = button.hint("Choose a section of the session");
    let menu = kit::MenuButton::icon(room.id("sections"), button);
    let press = press(room);
    let list = list(&press, menu, outline, Some(at), !wide);
    if !wide {
        return vec![list];
    }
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

/// The list of the sections, after the other acts when it holds them.
fn list(
    press: &Press,
    menu: kit::MenuButton,
    outline: &Rc<Outline>,
    at: Option<usize>,
    acts: bool,
) -> AnyElement {
    let (press, outline) = (press.clone(), outline.clone());
    let menu = menu.items_when_open(move || {
        let mut items = Vec::new();
        if let Some(at) = at.filter(|_| acts) {
            items.extend(STEPS.map(|(step, _, name, key)| {
                let why = outline.step(at, step).err();
                let item = kit::MenuItem::new(name).key(key).blocked(why);
                item.on_click(pressed(&press, SectionAct::Step(step)))
            }));
            let open = kit::MenuItem::new(OPEN).key("Enter");
            items.push(open.on_click(pressed(&press, SectionAct::Open)));
        }
        for (to, label) in outline.labels().enumerate() {
            let item = kit::MenuItem::keyed(format!("section-{to}"), label);
            let item = item.checked(at == Some(to));
            let item = match to == 0 && !items.is_empty() {
                true => item.rule_before(),
                false => item,
            };
            let take = SectionAct::Take(outline.revision(), to);
            items.push(item.on_click(pressed(&press, take)));
        }
        items
    });
    menu.into_any_element()
}

pub(super) fn key(root: &mut SplatRoot, key: &str, own: bool, cx: &mut Context<SplatRoot>) -> bool {
    let opens = key == "enter" && own;
    if opens {
        act(root, SectionAct::Open, cx);
    }
    opens
}

/// The keys of a step. The tile comes into view with its new section, and the keyboard stays.
pub(crate) fn step(
    root: &mut SplatRoot,
    grid: &ShownGrid,
    step: Step,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let readers = grid.tiles().into_iter().flat_map(|(key, tile)| {
        let tabs = tile
            .tabs
            .iter()
            .filter(|tab| tab.kind == Kind::CurrentScene);
        tabs.map(move |tab| key.with(&tab.id))
    });
    let readers: Vec<TabKey> = readers.collect();
    let shows = |key: &&TabKey| current_tab(root, &key.tile).as_ref() == Some(*key);
    let shown = readers.iter().find(shows);
    let Some(tab) = shown.or(readers.first()) else {
        root.app.screen.acts.refuse(NO_TILE.to_owned());
        return;
    };
    // An input method that still composes a word holds its tab, and the section with it.
    let stays = shown.is_none() && !tabs::can_leave(root, &tab.tile, window, cx);
    if !stays && act(root, SectionAct::Step(step), cx) {
        tabs::show(root, tab, window, cx);
        root.pages.screen.grid(&tab.tile.grid).reveal = Some(tab.tile.tile.clone());
    }
}
