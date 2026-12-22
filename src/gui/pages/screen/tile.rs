//! One tile: its title line, its body and its rows. Each kind gives a [`View`].
use super::{acts_on, tabs, tiles};
use crate::gui::theme::{self, Density, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Kind, Rect, ShownGrid, Target, Tile, TileKey, Title};
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Pixels, SharedString, Styled, Window, div, prelude::*, px,
};
use kit::WithTooltip as _;
use std::{cell::Cell, collections::HashMap, rc::Rc};

pub(crate) use crate::screen::TabKey;

/// What a kind shows in its tile.
pub(super) struct View {
    /// Controls at the end of the title line.
    pub actions: Vec<AnyElement>,
    /// The words of the warning mark in the title line.
    pub warning: Option<String>,
    pub body: Body,
}

pub(super) enum Body {
    /// Content in the tile's own scroll.
    Content(AnyElement),
    /// Content that fills the body and scrolls itself.
    Fills(AnyElement),
    Empty {
        words: String,
        action: Option<AnyElement>,
    },
    /// What the tile shows cannot be read or found.
    Missing { words: String, next: Option<String> },
}

impl View {
    pub fn body(body: Body) -> Self {
        Self {
            actions: Vec::new(),
            warning: None,
            body,
        }
    }

    pub fn empty(words: impl Into<String>, action: Option<AnyElement>) -> Self {
        let words = words.into();
        Self::body(Body::Empty { words, action })
    }

    /// The title line shows a mark with these words.
    pub fn warned(mut self, words: impl Into<String>) -> Self {
        self.warning = Some(words.into());
        self
    }

    pub fn missing(words: impl Into<String>, next: Option<&str>) -> Self {
        let (words, next) = (words.into(), next.map(str::to_owned));
        Self::body(Body::Missing { words, next })
    }
}

/// The tab a view is for, and its room.
pub(super) struct Room {
    pub key: TabKey,
    pub arranging: bool,
    pub width: Pixels,
    pub height: Pixels,
    pub body_height: Pixels,
    /// The width for `View::actions`.
    pub actions: Pixels,
    /// The entry's actions are in the tab menu.
    pub compact_entry: bool,
}

impl Room {
    /// The first lines of a note, for Arrange.
    pub fn preview(&self, words: &str) -> AnyElement {
        kit::TileProse::preview(words, self.content_width(), self.height)
    }

    pub fn content_width(&self) -> Pixels {
        self.width - theme::SCROLL_BAR_WIDTH
    }

    /// The controls of a row go under its words.
    pub fn narrow(&self) -> bool {
        self.content_width() < px(320.0)
    }
}

/// Whether a tab shows in Play, so that its controls act.
pub(super) fn plays(root: &mut SplatRoot, key: &TabKey) -> bool {
    acts_on(root, &key.tile.grid, false)
        && super::current_tab(root, &key.tile).as_ref() == Some(key)
}

/// A handler of a control in a tab.
pub(super) fn on<E: ?Sized + 'static>(
    key: &TabKey,
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot, &E, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    let key = key.clone();
    cx.listener(move |root, event, window, cx| {
        if plays(root, &key) {
            act(root, event, window, cx);
            cx.notify();
        }
    })
}

pub(super) fn on_act(
    key: &TabKey,
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let handler = on(key, cx, move |root, (): &(), window, cx| {
        act(root, window, cx)
    });
    move |window, cx| handler(&(), window, cx)
}

/// One tile of the grid shown.
pub(super) struct Slot<'a> {
    pub shown: &'a Rc<ShownGrid>,
    pub key: &'a TileKey,
    pub tile: &'a Tile,
    /// Its place in reading order, from 1.
    pub number: usize,
    pub rect: Rect,
    /// The part of `rect` where its lines fit the view.
    pub reading: Rect,
    /// How many tiles show each heading.
    pub headings: &'a HashMap<&'a str, usize>,
    /// Every tile's title, in Arrange only.
    pub titles: Option<&'a Rc<super::Titles>>,
}

fn body_least(arranging: bool) -> Pixels {
    match arranging {
        true => theme::MIN_TARGET,
        false => Density::Read.control() + theme::HAIRLINE_WIDTH,
    }
}

const TITLE_LINE: Pixels = Density::Read.row();

/// The height of a tile that its rows make `saved` high.
pub(super) fn height(saved: f32, arranging: bool) -> f32 {
    let least = TITLE_LINE + theme::UNDERLINE_WIDTH + body_least(arranging);
    saved.max(f32::from(least))
}

fn title_width(window: &Window, title: &Title) -> Pixels {
    let words = match title {
        Title::Kind(words) => words.to_uppercase(),
        Title::Words(words) => words.clone(),
    };
    kit::measure::width(window, Type::Label, &words)
}

/// The width of a control in the title line, with its gap.
const CONTROL: Pixels = px(28.0 + crate::design::S);

pub(super) fn render(
    root: &mut SplatRoot,
    slot: Slot<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Slot {
        key,
        tile,
        number,
        rect,
        reading,
        ..
    } = slot;
    let c = colors();
    let arranging = slot.titles.is_some();
    let temporary = root.app.screen.temporary();
    let active = super::selected(root, key, tile);
    let active = active.map(|tab| (key.with(&tab.id), tab.kind.clone()));
    let kind = active.as_ref().map(|(_, kind)| kind);
    let focus = root.pages.screen.tile(key, cx).focus.clone();
    let focused = focus.contains_focused(window, cx);
    let has_strip = tile.tabs.len() > 1;
    let title = match kind.filter(|_| !has_strip) {
        Some(kind) => super::live_title(root, kind),
        None => tile.title(),
    };
    let (width, height) = (px(rect.width), px(rect.height));
    let line = width - theme::SCROLL_BAR_WIDTH;
    let title_width = match has_strip {
        true => tabs::minimum_width(),
        false => title_width(window, &title),
    };
    let compact = line < tabs::minimum_width() + CONTROL * 5.0;
    let strip_least = tabs::minimum_width() + kit::IconButton::SIZE * 4. + tabs::marks_width(tile);
    let settings = active.as_ref().filter(|(_, kind)| {
        let fits = !has_strip || line >= strip_least;
        !arranging && !temporary && matches!(kind, Kind::Section(_)) && fits
    });
    let settings = settings.map(|(tab, _)| super::settings::section_button(tab, cx));
    let settings_room = if settings.is_some() { CONTROL } else { px(0.) };
    let picker = (!arranging)
        .then(|| tiles::entries::picker(root, key, cx))
        .flatten();
    let searching = picker.is_some();

    let actions = (line - title_width - CONTROL * 2. - settings_room - S).max(px(0.));
    let above = TITLE_LINE + theme::UNDERLINE_WIDTH;
    // The party's source goes under a title that leaves no room for it.
    let second_line = !arranging
        && !searching
        && kind == Some(&Kind::Party)
        && actions < theme::MIN_TARGET + S * 2.
        && height >= above + Type::Small.line_px() + body_least(false);
    let above = above
        + if second_line {
            Type::Small.line_px()
        } else {
            px(0.)
        };
    let gap = (height - above - body_least(arranging)).clamp(px(0.0), S);
    let mut view = match &active {
        Some((tab, kind)) => {
            let room = Room {
                key: tab.clone(),
                arranging,
                width: px(reading.width),
                height: match arranging {
                    true => height.min(window.viewport_size().height),
                    false => height,
                },
                body_height: height - above - gap,
                actions: if second_line { line } else { actions },
                compact_entry: compact && has_strip && !arranging && matches!(kind, Kind::Entry(_)),
            };
            root.pages.screen.tab(tab, cx).row_focus.drawn = false;
            let view = tiles::view(root, kind, &room, window, cx);
            if !arranging && root.pages.screen.tab(tab, cx).row_focus.ended(window, cx) {
                window.focus(&focus, cx);
            }
            view
        }
        None => {
            let add = !arranging && !searching;
            let has_lookup = slot.shown.grid.has_lookup();
            let add = add.then(|| tabs::add_menu(key, tile, has_lookup, false, cx));
            View::empty("No tabs.", add)
        }
    };
    let name = format!("screen-tile-{}-{}", key.grid, key.tile);
    let part = |part: &str| ElementId::Name(format!("{name}-{part}").into());
    // The controls that show only while the tile is in use.
    let mut quiet = Vec::new();
    let mut controls = Vec::new();
    if let Some(titles) = slot.titles {
        let tight = line < (kit::IconButton::SIZE + XS) * 5.;
        let active = active.as_ref();
        view.actions =
            super::arrange::tile_actions(slot.shown, titles, (key, tile), active, tight, cx);
        if let Body::Empty { action, .. } = &mut view.body {
            *action = None;
        }
    } else if searching {
        view.actions.clear();
    } else if temporary {
    } else if let Some((tab, _)) = &active {
        let (menu, hides_tabs) = tabs::tab_actions(root, tab, tile, compact, cx);
        quiet.extend(settings);
        if hides_tabs {
            &mut controls
        } else {
            &mut quiet
        }
        .push(menu);
        quiet.push(tabs::add_menu(
            key,
            tile,
            slot.shown.grid.has_lookup(),
            false,
            cx,
        ));
    } else {
        let removed = key.clone();
        let remove = super::on_grid(cx, &key.grid, false, move |root, _, _| {
            let done = root.app.screen.remove_tile(&removed);
            super::taken(root, done);
        });
        let id = ElementId::Name(format!("screen-remove-empty-{}", key.tile).into());
        let button = kit::IconButton::new(id, icons::REMOVE, "Remove empty tile");
        controls.push(button.on_click(remove).into_any_element());
    }

    let (heading, overlay) = if let Some((field, results)) = picker {
        (field, results)
    } else if has_strip {
        let room = line - CONTROL - settings_room;
        (
            tabs::strip(root, key, tile, (room, arranging), window, cx),
            None,
        )
    } else {
        let taken = (kit::IconButton::SIZE + XS) * (quiet.len() + view.actions.len()) as f32;
        let words = shown_title(root, kind, &title, slot.headings, line - taken, window);
        let ink = if focused { c.text } else { c.muted };
        let full = kind.and_then(|kind| super::source_name(root, kind));
        let full = full.map_or_else(|| title.to_string(), |source| format!("{title} · {source}"));
        let tip = match kind.filter(|_| arranging).and_then(Kind::summary) {
            Some(summary) => format!("{title} · {summary}"),
            None if !arranging && number <= 9 => format!("{full} · Alt+{number}"),
            None => full.clone(),
        };
        let caption = div().id(part("title-words")).w_full();
        let caption = caption.child(title_words(&words, ink)).with_tooltip(tip);
        let caption = match kind {
            Some(_) => {
                let tab = caption
                    .role(gpui::Role::Tab)
                    .aria_label(full)
                    .aria_selected(true);
                kit::target(tab, format!("tab {title}"))
            }
            None => caption,
        };
        (caption.into_any_element(), None)
    };
    let mark = match &view.body {
        Body::Missing { words, .. } => Some(words),
        _ => view.warning.as_ref(),
    };
    let mark = mark.filter(|_| !searching).map(|words| {
        let status = div()
            .id(part("missing"))
            .flex_none()
            .role(gpui::Role::Status)
            .aria_label(words.clone())
            .child(kit::icon(icons::WARN, Type::Body, c.result.warning))
            .with_tooltip(words.clone());
        kit::target(status, format!("Warning: {words}"))
    });
    let numbered = window.modifiers().alt || (arranging && line >= theme::MIN_TARGET * 6.);
    let digit = (number <= 9 && numbered).then(|| {
        let digit = kit::text(Type::Small, c.muted, number.to_string());
        kit::target(div().pr(XS).child(digit), format!("Tile number {number}"))
    });
    let actions = (!view.actions.is_empty()).then(|| {
        kit::flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .children(view.actions)
    });
    let (beside, below) = if second_line {
        (None, actions)
    } else {
        (actions, None)
    };
    let quiet = quiet.into_iter().map(|control| {
        let control = div().flex_none().child(control);
        match focused {
            true => control,
            false => control
                .opacity(0.)
                .group_hover(SharedString::from(name.clone()), |style| style.opacity(1.)),
        }
    });
    let tight = compact || line < title_width + CONTROL * 3.0 + settings_room;
    let title_line = kit::h_flex()
        .gap(if tight { px(0.0) } else { S })
        .h(TITLE_LINE)
        .flex_none()
        .pr(theme::SCROLL_BAR_WIDTH)
        .children(digit)
        .child(div().flex_1().min_w_0().child(heading))
        .children(beside)
        .children(controls)
        .children(quiet)
        .children(mark);
    let (thick, color) = match focused {
        true => (theme::UNDERLINE_WIDTH, c.accent),
        false => (theme::HAIRLINE_WIDTH, c.hairline),
    };
    let rule = kit::v_flex()
        .h(theme::UNDERLINE_WIDTH)
        .w_full()
        .flex_none()
        .justify_end();
    let header = kit::v_flex()
        .child(title_line)
        .children(below)
        .child(rule.child(div().w_full().h(thick).bg(color)))
        .child(kit::gap(gap));

    let play = active.as_ref().filter(|_| !arranging);
    let state = play.map(|(tab, kind)| (root.pages.screen.tab(tab, cx), kind));
    let (find, scroll) = state.map_or((None, None), |(state, kind)| {
        let finds = matches!(kind, Kind::CurrentScene | Kind::Section(_) | Kind::Entry(_));
        (finds.then(|| state.find.clone()), Some(state.body.clone()))
    });
    let scroll = scroll.filter(|_| !matches!(view.body, Body::Fills(_)));
    let mut content = body(view.body);
    if let Some(titles) = slot.titles {
        let preview = div().h_full().ml(px(reading.x - rect.x));
        let preview = preview
            .w(px(reading.width) - theme::MIN_TARGET)
            .child(content);
        let preview = kit::target(preview, format!("preview {title}")).into_any_element();
        content = super::arrange::movable(key, &titles[&key.tile], preview, cx);
    }
    let scope = scope_of(key);
    let mut pane = kit::Pane::new(scope.name().clone()).flush().header(header);
    if let Some(handle) = &find {
        pane = pane.find(handle, "Find in tile");
    }
    let pane = match (scroll, overlay) {
        (Some(scroll), None) => pane.scroll_ruled(&scroll).child(content),
        (scroll, overlay) => {
            let content = match scroll {
                Some(scroll) => {
                    kit::scroll::scroll_column_with(part("body-scroll"), &scroll, content)
                        .into_any_element()
                }
                None => content,
            };
            let body = div()
                .relative()
                .size_full()
                .child(content)
                .children(overlay);
            pane.fixed().child(body)
        }
    };
    let tile_box = div()
        .id(part("box"))
        .group(SharedString::from(name.clone()));
    let tile_box = tile_box.when_some(find, |tile, handle| {
        tile.on_action(handle.on_find())
            .on_action(handle.on_replace())
    });
    let tile_box = if arranging {
        kit::pane_step::stop(scope.name().clone(), tile_box)
    } else if kind == Some(&Kind::Lookup) {
        crate::gui::pages::lookup::takes_input(tile_box, &scope, cx)
    } else {
        scope.surface(tile_box)
    };
    let dragged = root
        .pages
        .screen
        .arrange
        .drag
        .as_ref()
        .is_some_and(|drag| drag.key == *key);
    let tile_box = kit::focus::tab_stop(tile_box, &focus, kit::focus::Ring::None, window, cx)
        .size_full()
        .child(kit::pane_step::takes_keyboard(scope.name(), &focus))
        .aria_label(format!("{title}, tile {number}"))
        .role(gpui::Role::Group)
        .when(dragged, |tile| tile.opacity(kit::button::DISABLED_OPACITY))
        .child(pane);
    let tile_box = match slot.titles {
        Some(titles) => {
            let layer = super::arrange::tile_layer(key, &titles[&key.tile], (width, height), cx);
            tile_box.children(layer)
        }
        None => {
            let key = key.clone();
            // A key that acts brings its tile into view first.
            let reveal = cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                let acts = match stroke.key.as_str() {
                    "delete" | "enter" | "space" => true,
                    key => matches!(key.as_bytes(), [b'1'..=b'9']),
                };
                let grid = root.pages.screen.grid(&key.grid);
                if acts
                    && !stroke.modifiers.modified()
                    && !kit::field::typing(window)
                    && grid.outside(rect)
                {
                    grid.reveal = Some(key.tile.clone());
                    cx.stop_propagation();
                    cx.notify();
                }
            });
            tile_box
                .capture_key_down(reveal)
                .on_scroll(|_, _, cx| cx.stop_propagation())
        }
    };
    let tile_box = kit::target(tile_box, format!("tile {title}"));
    kit::target(tile_box, kit::button::element_name(&part("box"))).into_any_element()
}

/// The title that fits `room` and tells the tile from the others.
fn shown_title(
    root: &SplatRoot,
    kind: Option<&Kind>,
    title: &Title,
    headings: &HashMap<&str, usize>,
    room: Pixels,
    window: &Window,
) -> Title {
    match kind {
        Some(Kind::QuickActions(_)) if title_width(window, title) > room => {
            let short = Title::Kind("Actions".to_owned());
            match title_width(window, &short) + S <= room {
                true => short,
                false => Title::Kind("Quick".to_owned()),
            }
        }
        Some(Kind::Lookup) if root.app.lookup.tracker_view() => Title::Kind("Trackers".to_owned()),
        Some(Kind::Section(section)) => {
            let repeats = headings
                .get(section.heading.as_str())
                .is_some_and(|count| *count > 1);
            let source = match &section.target {
                Target::Note(path) => {
                    let file = path.rsplit('/').next().unwrap_or(path);
                    file.strip_suffix(".md").unwrap_or(file)
                }
                Target::ThisSession if repeats => "This session",
                Target::ThisSession => return title.clone(),
            };
            Title::Words(format!("{title} · {source}"))
        }
        _ => title.clone(),
    }
}

pub(super) fn body(body: Body) -> AnyElement {
    match body {
        Body::Content(content) | Body::Fills(content) => content,
        Body::Empty { mut words, action } => {
            if !words.ends_with(['.', '?', '!', '…']) {
                words.push('.');
            }
            let words = kit::text(Type::Body, colors().muted, words);
            let column = kit::v_flex().items_start().gap(S).child(words);
            column.children(action).into_any_element()
        }
        Body::Missing { words, next } => kit::v_flex()
            .min_w_0()
            .child(kit::body_text(words))
            .children(next.map(|next| kit::text(Type::Body, colors().muted, next)))
            .into_any_element(),
    }
}

pub(super) fn title_words(title: &Title, color: gpui::Hsla) -> gpui::Div {
    match title {
        Title::Kind(words) => kit::text::one_line(Type::Label, color, words.clone()),
        Title::Words(words) => kit::text::as_written(Type::Label, color, words.clone()).truncate(),
    }
}

fn scope_of(key: &TileKey) -> kit::UndoScope {
    let name = format!("screen-tile-{}-{}-pane", key.grid, key.tile);
    kit::UndoScope::new(ElementId::Name(name.into()))
}

/// Where Ctrl+Z finds what a tile did.
pub(crate) fn scope(key: &TabKey) -> kit::UndoScope {
    scope_of(&key.tile)
}

pub(super) type RowAct = Rc<dyn Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>)>;

/// One row of a tile. A press on it runs `act`.
pub(super) struct RowContent {
    pub name: String,
    pub hover: Option<String>,
    pub content: AnyElement,
    pub act: RowAct,
    pub button: Option<RowButton>,
    pub asides: Vec<Aside>,
    pub menu: Vec<MenuChoice>,
    /// The asides show on hover in a row of this width.
    pub hover_width: Option<Pixels>,
}

impl RowContent {
    pub fn new(name: impl Into<String>, content: impl IntoElement, act: RowAct) -> Self {
        Self {
            name: name.into(),
            hover: None,
            content: content.into_any_element(),
            act,
            button: None,
            asides: Vec::new(),
            menu: Vec::new(),
            hover_width: None,
        }
    }
}

/// The main act of a row's item.
pub(super) struct RowButton {
    /// Under the words, after this link.
    pub below: bool,
    pub link: Option<AnyElement>,
    pub label: String,
    pub icon: Option<&'static str>,
    pub hint: Option<String>,
    pub name: String,
    pub act: RowAct,
}

/// A small control at the end of a row.
pub(super) struct Aside {
    /// None draws the button of the row's menu.
    pub icon: Option<&'static str>,
    pub label: &'static str,
    pub name: String,
    /// The key that presses it from the row.
    pub key: Option<&'static str>,
    pub blocked: Option<String>,
    pub act: RowAct,
}

pub(super) struct MenuChoice {
    pub label: String,
    pub blocked: Option<String>,
    pub rule_before: bool,
    pub act: RowAct,
}

/// The parts of a row that take the keyboard: the row, its button, its link and two asides.
type Handles = [FocusHandle; 5];

/// The keyboard's place in the rows of a tab. It follows an item that moves.
#[derive(Default)]
pub(crate) struct RowFocus {
    /// Each item's key, with a number when several have it.
    pub(crate) ids: Vec<String>,
    pub(super) handles: Vec<Handles>,
    spans: Vec<(f32, f32)>,
    view: Pixels,
    drawn: bool,
}

impl RowFocus {
    pub(crate) fn held(&self, window: &Window, cx: &gpui::App) -> Option<usize> {
        let focused = window.focused(cx)?;
        self.handles.iter().position(|row| row.contains(&focused))
    }

    /// The rows are gone, and the keyboard was in them.
    fn ended(&mut self, window: &Window, cx: &gpui::App) -> bool {
        !self.drawn && self.held(window, cx).is_some() && {
            *self = Self::default();
            true
        }
    }

    fn reveal(&self, scroll: &gpui::ScrollHandle, at: usize) {
        let (top, bottom) = self.spans[at];
        let mut offset = scroll.offset();
        offset.y = offset.y.max(-px(top)).min(self.view - px(bottom));
        scroll.set_offset(offset);
    }
}

/// What a row needs to draw its own link.
pub(super) struct RowControls {
    pub focused: bool,
    key: TabKey,
    name: String,
    link: Option<FocusHandle>,
    linked: Cell<bool>,
}

impl RowControls {
    /// The item's name as a link. None in Arrange, where nothing acts.
    pub fn link(
        &self,
        words: impl Into<SharedString>,
        to: Option<crate::lookup::card::Destination>,
        act: RowAct,
        cx: &mut Context<SplatRoot>,
    ) -> Option<AnyElement> {
        let focus = self.link.clone()?;
        self.linked.set(true);
        let link = kit::Link::object(row_id("link", &self.name), words, to);
        let link = link
            .cut()
            .keyboard(focus, None, None)
            .on_click(press(&self.key, act, cx));
        Some(in_row(link).into_any_element())
    }
}

fn row_id(part: &str, name: &str) -> ElementId {
    ElementId::Name(format!("screen-row-{part}-{name}").into())
}

fn press(
    key: &TabKey,
    act: RowAct,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let act = on(key, cx, move |root, _, window, cx| act(root, window, cx));
    move |event, window, cx| {
        cx.stop_propagation();
        act(event, window, cx);
    }
}

fn in_row(control: impl IntoElement) -> gpui::Div {
    kit::row_control(div().flex().min_w_0()).child(control)
}

/// The rows of `items`, each a key and a height, and `foot` under them when one row still fits.
#[allow(
    clippy::too_many_arguments,
    reason = "the window and context of a draw"
)]
pub(super) fn rows(
    root: &mut SplatRoot,
    room: &Room,
    items: Vec<(String, Pixels)>,
    foot: Option<AnyElement>,
    row: impl Fn(
        &mut SplatRoot,
        usize,
        &RowControls,
        &mut Window,
        &mut Context<SplatRoot>,
    ) -> RowContent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Body {
    let key = &room.key;
    let mut top = 0.0;
    let mut spans = Vec::with_capacity(items.len());
    for (_, height) in &items {
        spans.push((top, top + f32::from(*height)));
        top += f32::from(*height);
    }
    if room.arranging {
        let mut column = kit::v_flex().w_full();
        for (at, (_, height)) in items.iter().enumerate() {
            if px(spans[at].0) >= room.height {
                break;
            }
            let controls = RowControls {
                focused: false,
                key: key.clone(),
                name: String::new(),
                link: None,
                linked: Cell::default(),
            };
            let content = row(root, at, &controls, window, cx).content;
            let line = kit::v_flex().h(*height).flex_none().justify_center();
            column = column.child(line.child(content));
        }
        return Body::Content(column.into_any_element());
    }
    let foot_height = Density::Read.control() + S;
    let first = spans.first().map_or(0.0, |span| span.1);
    let foot = foot.filter(|_| room.body_height >= px(first) + foot_height);
    let view = room.body_height - if foot.is_some() { foot_height } else { px(0.) };
    let scroll = follow(root, key, numbered(items), spans, view, window, cx);
    let state = &root.pages.screen.tab(key, cx).row_focus;
    let (spans, ids, handles) = (
        state.spans.clone(),
        state.ids.clone(),
        state.handles.clone(),
    );
    let element = key.element_name();
    let drawn = kit::placed_rows(&spans, &scroll, f32::from(view), |at| {
        let handles = &handles[at];
        let controls = RowControls {
            focused: handles[0].is_focused(window),
            key: key.clone(),
            name: format!("{element}-{}", ids[at]),
            link: Some(handles[2].clone()),
            linked: Cell::default(),
        };
        let given = row(root, at, &controls, window, cx);
        row_element(
            &controls,
            given,
            handles,
            px(spans[at].1 - spans[at].0),
            window,
            cx,
        )
    });
    let id = ElementId::Name(format!("screen-rows-{element}").into());
    let column = kit::scroll::scroll_column_with(id, &scroll, drawn);
    // The rows' own inset is outside the tile's text edge.
    let column = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(-XS)
        .right_0()
        .child(column);
    let rows = div()
        .relative()
        .size_full()
        .child(column)
        .child(kit::scroll::foot_rule(&scroll));
    Body::Fills(match foot {
        Some(foot) => {
            let id = format!("screen-tile-{}-{}-foot", key.tile.grid, key.tile.tile);
            let foot = div()
                .id(ElementId::Name(id.into()))
                .pt(S)
                .flex()
                .items_start()
                .child(foot);
            let rows = div().flex_1().min_h_0().child(rows);
            let column = kit::v_flex().size_full().child(rows);
            column
                .child(foot.flex_none().h(foot_height))
                .into_any_element()
        }
        None => rows.into_any_element(),
    })
}

fn numbered(items: Vec<(String, Pixels)>) -> Vec<String> {
    let mut counts = HashMap::new();
    for (key, _) in &items {
        counts.entry(key.clone()).or_insert((0, 0)).1 += 1;
    }
    let ids = items.into_iter().map(|(key, _)| {
        let (nth, of) = counts.get_mut(&key).expect("each key was counted");
        *nth += 1;
        format!("{key}~{nth}of{of}")
    });
    ids.collect()
}

/// Match the keyboard to the items now. The held row stays in view when it or the room moves.
fn follow(
    root: &mut SplatRoot,
    key: &TabKey,
    ids: Vec<String>,
    spans: Vec<(f32, f32)>,
    view: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::ScrollHandle {
    let state = root.pages.screen.tab(key, cx);
    let (scroll, tile) = (state.body.clone(), state.focus.clone());
    let rows = &mut state.row_focus;
    let held = rows.held(window, cx);
    let gone = held.map(|at| rows.ids[at].clone());
    let moved = rows.spans != spans || rows.view != view;
    if rows.ids != ids {
        let mut kept: HashMap<_, _> = rows.ids.drain(..).zip(rows.handles.drain(..)).collect();
        let new = |_| cx.focus_handle().tab_stop(true);
        let handles = ids
            .iter()
            .map(|id| kept.remove(id).unwrap_or_else(|| std::array::from_fn(new)));
        rows.handles = handles.collect();
        rows.ids = ids;
    }
    (rows.spans, rows.view, rows.drawn) = (spans, view, true);
    if let Some(id) = gone {
        match rows.ids.iter().position(|now| *now == id) {
            Some(at) if moved || held != Some(at) => rows.reveal(&scroll, at),
            Some(_) => {}
            None => window.focus(&tile, cx),
        }
    }
    scroll
}

/// Move the keyboard to the next or the previous row.
pub(super) fn step_rows(
    root: &mut SplatRoot,
    key: &TabKey,
    command: kit::ListCommand,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let state = root.pages.screen.tab(key, cx);
    let rows = &state.row_focus;
    let held = rows.held(window, cx);
    let Some(kit::ListEffect::Select(next)) = command.effect(held.into(), rows.ids.len(), 1) else {
        return false;
    };
    rows.reveal(&state.body, next);
    let focus = rows.handles[next][0].clone();
    window.focus(&focus, cx);
    true
}

fn row_element(
    controls: &RowControls,
    given: RowContent,
    handles: &Handles,
    height: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (key, name) = (&controls.key, controls.name.as_str());
    let menu = row_id("menu", name);
    // The keyboard leaves a control that the row no longer draws.
    let drawn = [
        true,
        given.button.is_some(),
        controls.linked.get(),
        !given.asides.is_empty(),
        given.asides.len() > 1,
    ];
    if (0..5).any(|part| !drawn[part] && handles[part].is_focused(window)) {
        window.focus(&handles[0], cx);
    }
    let mut keyed = Vec::new();
    let mut gap = theme::L;
    let mut asides = Vec::new();
    for (at, (aside, focus)) in given.asides.into_iter().zip(&handles[3..]).enumerate() {
        let id = match at {
            0 => row_id("aside", name),
            _ => row_id("aside", &format!("{name}-{at}")),
        };
        keyed.extend(aside.key.map(|key| (key, aside.act.clone())));
        let act = press(key, aside.act, cx);
        let button = match aside.icon {
            None if aside.label.is_empty() => {
                let menu = menu.clone();
                kit::IconButton::more(id, &aside.name)
                    .row_menu(&menu, window, cx)
                    .track(focus)
                    .blocked(aside.blocked)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        kit::menu::open_popup(menu.clone(), window, cx);
                    })
                    .into_any_element()
            }
            icon => {
                let button = kit::Button::quiet(id, aside.label)
                    .name(aside.name.clone())
                    .hint(aside.name)
                    .focus_handle(focus)
                    .blocked(aside.blocked)
                    .density(Density::Read);
                let button = icon.into_iter().fold(button, kit::Button::icon);
                button.on_click(act).into_any_element()
            }
        };
        if aside.label.is_empty() {
            gap = XS;
        }
        asides.push(in_row(button));
    }
    let group = SharedString::from(format!("shortcuts-{name}"));
    let fades = given.hover_width.is_some() && !handles.iter().any(|part| part.is_focused(window));
    let asides = (!asides.is_empty()).then(|| {
        let asides = kit::h_flex().ml(gap).flex_none().children(asides);
        asides.when(fades, |asides| {
            asides
                .opacity(0.)
                .group_hover(group.clone(), |style| style.opacity(1.))
        })
    });
    let content = div()
        .id(ElementId::Name(format!("screen-row-{name}").into()))
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .child(given.content)
        .when_some(given.hover, |content, hover| {
            content.tooltip(kit::tooltip::tip(hover.into()))
        });
    let act = given.act;
    let row = kit::Row::new(row_id("press", name), given.name)
        .steady()
        .focus_handle(&handles[0])
        .selected(controls.focused)
        .height(height)
        .on_click(on(key, cx, move |root, _, window, cx| {
            act(root, window, cx)
        }));
    let row = match given.button {
        Some(button) => {
            let mut action = kit::Button::quiet(row_id("act", name), button.label)
                .name(button.name)
                .focus_handle(&handles[1])
                .density(Density::Read)
                .on_click(press(key, button.act, cx));
            action = button.icon.into_iter().fold(action, kit::Button::icon);
            action = button.hint.into_iter().fold(action, kit::Button::hint);
            if button.below {
                let line = match button.link {
                    Some(link) => kit::h_flex().child(link).child(in_row(action)),
                    None => {
                        let action = kit::button::inset_toolbar(action);
                        kit::h_flex().child(in_row(action).ml(-XS))
                    }
                };
                let line = line.flex_none().items_center().gap(XS).children(asides);
                let words = content.w_full();
                row.child(
                    kit::v_flex()
                        .size_full()
                        .items_start()
                        .child(words)
                        .child(line),
                )
            } else {
                row.child(content.h_full())
                    .child(in_row(action))
                    .children(asides)
            }
        }
        None => row.child(content.h_full()).children(asides),
    };
    let keys = on(
        key,
        cx,
        move |root, event: &gpui::KeyDownEvent, window, cx| {
            let stroke = &event.keystroke;
            let act = keyed.iter().find(|(key, _)| stroke.key == *key);
            if let Some((_, act)) = act.filter(|_| !stroke.modifiers.modified()) {
                cx.stop_propagation();
                act(root, window, cx);
            }
        },
    );
    let line = div()
        .relative()
        .w_full()
        .h(height)
        .pr(XS)
        .on_key_down(keys)
        .child(row);
    let line = line.when_some(given.hover_width, |line, width| {
        line.max_w(width).group(group)
    });
    if given.menu.is_empty() {
        return line.into_any_element();
    }
    let open = kit::menu::is_open(&menu, window, cx).then(|| {
        let mut layer = kit::LayerMenu::new(menu.clone());
        for choice in given.menu {
            let act = choice.act;
            let item = kit::MenuItem::new(choice.label)
                .blocked(choice.blocked)
                .on_click(on(key, cx, move |root, _, window, cx| {
                    act(root, window, cx)
                }));
            layer = layer.item(if choice.rule_before {
                item.rule_before()
            } else {
                item
            });
        }
        layer.on_row()
    });
    let keyed = menu.clone();
    line.on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
        kit::menu::open_popup(menu.clone(), window, cx);
    })
    .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
        let (key, m) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        if (key == "f10" && m == gpui::Modifiers::shift()) || (key == "menu" && !m.modified()) {
            cx.stop_propagation();
            kit::menu::open_popup(keyed.clone(), window, cx);
        }
    })
    .children(open)
    .into_any_element()
}
