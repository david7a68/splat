//! One tile: its title line, its body and its rows. Each kind gives a [`View`].
use super::{acts_on, tabs, tiles};
use crate::design::memo::{Memo, Revised, Revision};
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{Kind, Rect, ShownGrid, Tile, TileKey};
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Pixels, SharedString, Styled, Window, div, prelude::*, px,
};
use kit::WithTooltip as _;
use std::{cell::Cell, collections::HashMap, rc::Rc, sync::Arc};

pub(crate) use crate::screen::TabKey;

pub(super) struct View {
    pub actions: Vec<AnyElement>,
    pub warning: Option<String>,
    pub body: Body,
}

pub(super) enum Body {
    Content(AnyElement),
    Fills(AnyElement),
    Empty {
        words: String,
        action: Option<AnyElement>,
    },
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

    pub fn warned(mut self, words: impl Into<String>) -> Self {
        self.warning = Some(words.into());
        self
    }

    pub fn under(mut self, words: String, first: impl IntoElement) -> Self {
        self.warning = Some(words);
        let column = kit::v_flex().child(first).child(body(self.body));
        self.body = Body::Content(column.into_any_element());
        self
    }

    pub fn missing(words: impl Into<String>, next: Option<&str>) -> Self {
        let words = words.into();
        let next = next.map(|next| kit::text(Type::Body, colors().muted, next.to_owned()));
        let column = kit::v_flex().min_w_0().child(kit::body_text(words.clone()));
        let column = column.children(next).into_any_element();
        Self::body(Body::Content(column)).warned(words)
    }
}

pub(super) struct Room<'a, 'b> {
    pub root: &'a mut SplatRoot,
    pub window: &'a mut Window,
    pub cx: &'a mut Context<'b, SplatRoot>,
    pub key: TabKey,
    pub arranging: bool,
    pub width: Pixels,
    pub height: Pixels,
    pub body_height: Pixels,
    pub actions: Pixels,
    /// What the title line has beside a name of [`tabs::NAME_MOST`] for each tab.
    pub spare: Pixels,
    pub compact_entry: bool,
}

impl Room<'_, '_> {
    pub fn preview(&self, words: &str) -> AnyElement {
        kit::TileProse::preview(words, self.content_width(), self.height)
    }

    pub fn content_width(&self) -> Pixels {
        self.width - theme::SCROLL_BAR_WIDTH
    }

    pub fn prose_size(&self) -> kit::ProseSize {
        kit::ProseSize::in_tile(self.content_width())
    }

    pub fn narrow(&self) -> bool {
        self.content_width() < px(320.0)
    }

    pub fn state(&mut self) -> &mut super::TabState {
        self.root.pages.screen.tab(&self.key, self.cx)
    }

    /// The id of a part of the tab. The Reader keeps a roll's result by it.
    pub fn id(&self, part: &str) -> ElementId {
        ElementId::Name(format!("screen-{}-{part}", self.key.element_name()).into())
    }

    pub fn on<E: ?Sized + 'static>(
        &self,
        act: impl Fn(&mut SplatRoot, &E, &mut Window, &mut Context<SplatRoot>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
        on(&self.key, self.cx, act)
    }

    pub fn link(
        &self,
        part: &str,
        words: &'static str,
        act: impl Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) + 'static,
    ) -> kit::Link {
        let press = self.on(move |root, _, window, cx| act(root, window, cx));
        kit::Link::new(self.id(part), words).on_click(press)
    }

    pub fn page_link(&self, words: &'static str, page: crate::Page) -> Option<AnyElement> {
        let open = self.link("open-page", words, move |root, _, cx| {
            root.show_page(page, cx)
        });
        (!self.arranging).then(|| open.into_any_element())
    }
}

pub(super) fn plays(root: &mut SplatRoot, key: &TabKey) -> bool {
    acts_on(root, &key.tile.grid, false)
        && super::current_tab(root, &key.tile).as_ref() == Some(key)
}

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
    let act = on(key, cx, move |root, (): &(), window, cx| {
        act(root, window, cx)
    });
    move |window, cx| act(&(), window, cx)
}

pub(super) struct Slot<'a> {
    pub shown: &'a Rc<ShownGrid>,
    pub key: &'a TileKey,
    pub tile: &'a Tile,
    pub number: usize,
    pub rect: Rect,
    pub section: Option<(&'a str, &'a str)>,
    pub titles: Option<&'a Rc<super::Titles>>,
}

fn body_least(arranging: bool) -> Pixels {
    match arranging {
        true => theme::MIN_TARGET,
        false => Density::Read.control() + theme::HAIRLINE_WIDTH,
    }
}

pub(super) const TITLE_LINE: Pixels = Density::Read.row();

pub(super) fn height(saved: f32, arranging: bool) -> f32 {
    let least = TITLE_LINE + theme::UNDERLINE_WIDTH + body_least(arranging);
    saved.max(f32::from(least))
}

pub(super) fn title_width(window: &Window, title: &str) -> Pixels {
    kit::measure::width(window, Type::Group, title)
}

pub(super) const CONTROL: Pixels = px(28.0 + crate::design::S);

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
    let tab_names = has_strip.then(|| tabs::Names::of(root, tile, slot.section, window));
    let title = match (&active, &tab_names) {
        (Some((tab, _)), Some(names)) => {
            names.title(tile, &tab.tab).unwrap_or_else(|| tile.title())
        }
        (Some((_, kind)), _) => super::shown_name(root, kind),
        _ => tile.title(),
    };
    // The name of a section changes in play. The tile keeps its own.
    let of = kind.map_or_else(|| title.clone(), |kind| super::live_title(root, kind));
    let (width, height) = (px(rect.width), px(rect.height));
    let line = width - theme::SCROLL_BAR_WIDTH;
    let caption = slot.section.map_or(title.as_str(), |(_, words)| words);
    let title_width = match has_strip {
        true => tabs::minimum_width(),
        false => title_width(window, caption),
    };
    let compact = line < tabs::minimum_width() + CONTROL * 5.0;
    // The names come first: the tab's menu has the settings too.
    let names = tab_names.as_ref();
    let names = names.map_or(title_width, tabs::Names::width);
    // A Section's status can give up its words before a tab gives up its name.
    let section = matches!(kind, Some(Kind::Section(_) | Kind::CurrentScene));
    let title_width = if section { names } else { title_width };
    let settings = active.as_ref().filter(|(_, kind)| {
        let fits = !has_strip || line >= names + CONTROL * 4.;
        !arranging && !temporary && matches!(kind, Kind::Section(_)) && fits
    });
    let settings = settings.map(|(tab, _)| super::settings::section_button(tab, cx));
    let settings_room = if settings.is_some() { CONTROL } else { px(0.) };
    let strip_room = line - CONTROL - settings_room;
    let tab_line = tab_names.map(|names| tabs::Line::of(root, key, names, strip_room, cx));
    let picker = (!arranging)
        .then(|| tiles::entries::picker(root, key, width, focused, window, cx))
        .flatten();
    let searching = picker.is_some();

    // A section with a source can keep both the full caption and its status
    // by using the smaller gap between controls before giving up status words.
    let tight = compact || line < names + CONTROL * 3.0 + settings_room;
    let title_gap = if tight {
        px(0.)
    } else if !has_strip && slot.section.is_some() {
        XS
    } else {
        S
    };
    let tools = if !has_strip && slot.section.is_some() {
        let count = if settings.is_some() { 3. } else { 2. };
        (kit::IconButton::SIZE + title_gap) * count + title_gap
    } else {
        CONTROL * 2. + settings_room + S
    };
    let actions = (line - title_width - tools).max(px(0.));
    let above = TITLE_LINE + theme::UNDERLINE_WIDTH;
    let second_line = !arranging
        && !searching
        && active.as_ref().is_some_and(|(tab, kind)| {
            let left = height - above - kit::IconButton::SIZE;
            *kind == Kind::Party
                && left >= body_least(false)
                && tiles::party::source_below(root, tab, (width, left), actions, window, cx)
        });
    // With no room for a second line, the party's rest takes the place of `Add tab`, which is in
    // Arrange too.
    let rest_only = !arranging
        && !searching
        && !has_strip
        && !second_line
        && kind == Some(&Kind::Party)
        && actions < kit::IconButton::SIZE
        && line >= title_width + S + kit::IconButton::SIZE * 2.;
    let actions = if rest_only {
        kit::IconButton::SIZE
    } else {
        actions
    };
    let above = above
        + if second_line {
            kit::IconButton::SIZE
        } else {
            px(0.)
        };
    // The buttons of the second line have their own room under them.
    let most = if second_line { px(0.) } else { S };
    let gap = (height - above - body_least(arranging)).clamp(px(0.0), most);
    let mut view = match &active {
        Some((tab, kind)) => {
            let mut room = Room {
                key: tab.clone(),
                arranging,
                width,
                height: match arranging {
                    true => height.min(window.viewport_size().height),
                    false => height,
                },
                body_height: height - above - gap,
                actions: if second_line { line } else { actions },
                spare: line - tabs::NAME_MOST * tile.tabs.len() as f32 - CONTROL * 2.,
                compact_entry: compact && has_strip && !arranging && matches!(kind, Kind::Entry(_)),
                root: &mut *root,
                window: &mut *window,
                cx: &mut *cx,
            };
            room.state().row_focus.drawn = false;
            let view = tiles::view(&mut room, kind);
            if !arranging && root.pages.screen.tab(tab, cx).row_focus.ended(window, cx) {
                window.focus(&focus, cx);
            }
            view
        }
        None => {
            let add = !arranging && !searching;
            let add = add.then(|| tabs::add_menu(key, tile, &slot.shown.grid, false, cx));
            View::empty("No tabs.", add)
        }
    };
    let name = format!("screen-tile-{}-{}", key.grid, key.tile);
    let part = |part: &str| ElementId::Name(format!("{name}-{part}").into());
    let mut quiet = Vec::new();
    let mut controls = Vec::new();
    if let Some(titles) = slot.titles {
        let tight = line < (kit::IconButton::SIZE + XS) * 5.;
        let active = active.as_ref();
        view.actions =
            super::arrange::tile_actions(root, slot.shown, titles, (key, tile), active, tight, cx);
        if let Body::Empty { action, .. } = &mut view.body {
            *action = None;
        }
    } else if searching {
        view.actions.clear();
    } else if temporary {
    } else if let Some(tab) = &active {
        let (menu, hides_tabs) =
            tabs::tab_actions(root, tab, (tile, tab_line.as_ref()), compact, window, cx);
        quiet.extend(settings);
        if hides_tabs {
            &mut controls
        } else {
            &mut quiet
        }
        .push(menu);
        if !rest_only || view.actions.is_empty() {
            quiet.push(tabs::add_menu(key, tile, &slot.shown.grid, false, cx));
        }
    } else {
        let removed = key.clone();
        let remove = super::on_grid(cx, &key.grid, false, move |root, window, cx| {
            super::arrange::remove(root, &removed, window, cx);
        });
        let id = ElementId::Name(format!("screen-remove-empty-{}", key.tile).into());
        let button = kit::IconButton::new(id, icons::REMOVE, "Remove empty tile");
        controls.push(button.on_click(remove).into_any_element());
    }

    let heading = if let Some(field) = picker {
        field
    } else if let Some(line) = &tab_line {
        tabs::strip(root, key, (tile, line), arranging, window, cx)
    } else {
        let taken = (kit::IconButton::SIZE + XS) * (quiet.len() + view.actions.len()) as f32;
        let words = shown_title(root, kind, caption, line - taken, window);
        let full = kind.and_then(|kind| super::source_name(root, kind));
        let full = full.map_or_else(|| title.clone(), |source| format!("{title} · {source}"));
        let tip = match kind.filter(|_| arranging).and_then(Kind::summary) {
            Some(summary) => format!("{title} · {summary}"),
            None if !arranging && number <= 9 => format!("{full} · Alt+{number}"),
            None => full.clone(),
        };
        let caption = div().id(part("title-words")).w_full();
        let caption = caption
            .child(tab_words(root, kind, &words, c.text))
            .with_tooltip(tip);
        let caption = match kind {
            Some(_) => {
                let tab = caption
                    .role(gpui::Role::Tab)
                    .aria_label(full)
                    .aria_selected(true);
                kit::target_as(tab, format!("tab {of}"), Some(gpui::Role::Tab))
            }
            None => caption,
        };
        caption.into_any_element()
    };
    let mark = view.warning.filter(|_| !searching).map(|words| {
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
    // The scroll bar starts below the title. Use the full line in a narrow Section strip.
    let close =
        compact && has_strip && !arranging && !searching && matches!(kind, Some(Kind::Section(_)));
    let actions = (!view.actions.is_empty()).then(|| {
        kit::flex_row()
            .flex_none()
            .items_center()
            .gap(if close { px(0.) } else { XS })
            .children(view.actions)
    });
    // On a line of their own the words start where the title starts.
    let (beside, below) = match second_line {
        true => (None, actions),
        false if kind == Some(&Kind::Party) => (actions.map(|words| words.ml(S)), None),
        false => (actions, None),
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
    let title_line = kit::h_flex()
        .gap(title_gap)
        .h(TITLE_LINE)
        .flex_none()
        .when(focused, |line| {
            line.relative().child(kit::results::keep_clear())
        })
        .pr(if close {
            px(0.)
        } else {
            theme::SCROLL_BAR_WIDTH
        })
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
        // The words are where they are in play.
        if let Some((tab, Kind::CurrentScene | Kind::Section(_))) = &active {
            let at = root.pages.screen.tab(tab, cx).body.offset().y;
            content = div().relative().top(at).child(content).into_any_element();
        }
        // The width that the words have in play, beside their scroll bar.
        let preview = div().h_full().w(line).child(content);
        let preview = kit::target(preview, format!("preview {title}")).into_any_element();
        content = super::arrange::movable(key, &titles[&key.tile], preview, cx);
    }
    let scope = scope_of(key);
    let mut pane = kit::Pane::new(scope.name().clone()).header(header);
    if let Some((tab, _)) = &active {
        pane = pane.rolls_of(part(&format!("rolls-{}", tab.tab)));
    }
    if let Some(handle) = &find {
        pane = pane.find(handle, "Find in tile");
    }
    let pane = match scroll {
        Some(scroll) => pane.scroll_ruled(&scroll).child(content),
        None => pane
            .fixed()
            .child(div().relative().size_full().child(content)),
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
        .is_some_and(|drag| drag.moves(key));
    let tile_box = kit::focus::tab_stop(tile_box, &focus, kit::focus::Ring::None, window, cx)
        .size_full()
        .aria_label(format!("{title}, tile {number}"))
        .role(gpui::Role::Group)
        .when(dragged, |tile| tile.opacity(kit::button::DISABLED_OPACITY))
        .child(pane);
    let fresh = (key.clone(), root.app.screen.revision());
    let fresh = root.pages.screen.fresh.as_ref() == Some(&fresh);
    // In Arrange the keys move or resize the whole tile. Keep its edges in view.
    let moving = arranging && focus.is_focused(window) && window.last_input_was_keyboard();
    let tile_box = tile_box.when(fresh || moving, |tile| {
        tile.child(kit::results::keep_clear())
    });
    let tile_box = match slot.titles {
        Some(titles) => {
            let layer = super::arrange::tile_layer(key, &titles[&key.tile], (width, height), cx);
            tile_box.children(layer)
        }
        None => {
            let key = key.clone();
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
    let tile_box = kit::target(tile_box, format!("tile {of}"));
    kit::target(tile_box, kit::button::element_name(&part("box"))).into_any_element()
}

fn shown_title(
    root: &SplatRoot,
    kind: Option<&Kind>,
    title: &str,
    room: Pixels,
    window: &Window,
) -> String {
    match kind {
        Some(Kind::QuickActions(_)) if title_width(window, title) > room => {
            let fits = title_width(window, "Actions") + S <= room;
            if fits { "Actions" } else { "Quick" }.to_owned()
        }
        Some(Kind::Lookup) if root.app.lookup.tracker_view() => "Trackers".to_owned(),
        _ => title.to_owned(),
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
    }
}

/// One look for each title, also for a tab.
pub(super) fn title_words(title: &str, color: gpui::Hsla) -> gpui::Div {
    kit::text::one_line(Type::Group, color, title.to_owned())
}

/// In a narrow strip the end of the file name can be the only difference between tabs.
pub(super) fn tab_words(
    root: &SplatRoot,
    kind: Option<&Kind>,
    title: &str,
    color: gpui::Hsla,
) -> gpui::Div {
    if let Some((index, at)) = kind.and_then(|kind| super::pinned_entry(root, kind))
        && index.items[at].file_clue.is_some()
    {
        return kit::text::path_line(Type::Group, color, title.to_owned());
    }
    title_words(title, color)
}

pub(super) fn scope_of(key: &TileKey) -> kit::PaneStop {
    let name = format!("screen-tile-{}-{}-pane", key.grid, key.tile);
    kit::PaneStop::new(ElementId::Name(name.into()))
}

pub(super) type RowAct = Rc<dyn Fn(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>)>;

#[derive(Clone)]
pub(super) struct Control {
    pub label: String,
    pub name: String,
    pub icon: Option<&'static str>,
    pub hint: Option<String>,
    pub key: Option<&'static str>,
    pub blocked: Option<String>,
    pub ruled: bool,
    pub act: RowAct,
}

impl Control {
    pub fn new(label: impl Into<String>, name: impl Into<String>, act: RowAct) -> Self {
        Self {
            label: label.into(),
            name: name.into(),
            icon: None,
            hint: None,
            key: None,
            blocked: None,
            ruled: false,
            act,
        }
    }

    fn button(&self, id: ElementId) -> kit::Button {
        let button = kit::Button::quiet(id, self.label.clone()).density(Density::Read);
        self.icon.into_iter().fold(button, kit::Button::icon)
    }

    pub fn width(&self, window: &Window) -> Pixels {
        self.button("measure".into()).width(window)
    }

    fn draw(self, id: ElementId, focus: &FocusHandle, room: &Room) -> kit::Button {
        let button = self.button(id).name(self.name).focus_handle(focus);
        let button = button.blocked(self.blocked);
        let button = button.on_click(press(self.act, room));
        self.hint.into_iter().fold(button, kit::Button::hint)
    }
}

pub(super) struct RowContent {
    pub name: String,
    pub hover: Option<String>,
    pub detail: Option<(String, bool)>,
    pub content: AnyElement,
    /// Stop beside short words while keeping the whole row clickable.
    pub text_width: Option<Pixels>,
    pub act: RowAct,
    pub button: Option<Control>,
    pub below: bool,
    pub under: Option<AnyElement>,
    pub asides: Vec<Control>,
    pub menu: Vec<Control>,
    pub hover_width: Option<Pixels>,
}

impl RowContent {
    pub fn new(name: impl Into<String>, content: impl IntoElement, act: RowAct) -> Self {
        Self {
            name: name.into(),
            hover: None,
            detail: None,
            content: content.into_any_element(),
            text_width: None,
            act,
            button: None,
            below: false,
            under: None,
            asides: Vec::new(),
            menu: Vec::new(),
            hover_width: None,
        }
    }
}

type Handles = [FocusHandle; 5];

/// The id of each row, and its top and bottom.
#[derive(Default, PartialEq)]
pub(crate) struct Laid {
    pub(crate) ids: Vec<String>,
    spans: Vec<(f32, f32)>,
}

impl Laid {
    fn of(items: Vec<(String, Pixels)>) -> Self {
        let mut top = 0.0;
        let spans = items.iter().map(|(_, height)| {
            let from = top;
            top += f32::from(*height);
            (from, top)
        });
        Self {
            spans: spans.collect(),
            ids: numbered(items),
        }
    }
}

#[derive(Default)]
pub(crate) struct RowFocus {
    pub(crate) laid: Arc<Laid>,
    pub(super) handles: Rc<Vec<Handles>>,
    size: Revised<(Pixels, Pixels)>,
    kept: Memo<(Revision, Revision), Arc<Laid>>,
    view: Pixels,
    drawn: bool,
}

impl RowFocus {
    pub(crate) fn held(&self, window: &Window, cx: &gpui::App) -> Option<usize> {
        let focused = window.focused(cx)?;
        self.handles.iter().position(|row| row.contains(&focused))
    }

    /// The id of the row that has the keyboard.
    pub(super) fn held_id(&self, window: &Window, cx: &gpui::App) -> Option<String> {
        self.held(window, cx).map(|at| self.laid.ids[at].clone())
    }

    fn ended(&mut self, window: &Window, cx: &gpui::App) -> bool {
        !self.drawn && self.held(window, cx).is_some() && {
            *self = Self::default();
            true
        }
    }

    fn reveal(&self, scroll: &gpui::ScrollHandle, at: usize) {
        let (top, bottom) = self.laid.spans[at];
        let mut offset = scroll.offset();
        offset.y = offset.y.max(-px(top)).min(self.view - px(bottom));
        scroll.set_offset(offset);
    }
}

#[derive(Default)]
pub(super) struct RowControls {
    pub focused: bool,
    name: String,
    link: Option<FocusHandle>,
    linked: Cell<bool>,
}

impl RowControls {
    /// Words that say what the press does.
    pub fn link(
        &self,
        words: impl Into<SharedString>,
        act: RowAct,
        room: &Room,
    ) -> Option<AnyElement> {
        self.draw_link(words.into(), None, act, room, kit::Link::act)
    }

    /// The name of the object that the press opens.
    pub fn name_link(
        &self,
        words: impl Into<SharedString>,
        to: Option<crate::lookup::card::Destination>,
        act: RowAct,
        room: &Room,
    ) -> Option<AnyElement> {
        self.draw_link(words.into(), to, act, room, |link| link)
    }

    fn draw_link(
        &self,
        words: SharedString,
        to: Option<crate::lookup::card::Destination>,
        act: RowAct,
        room: &Room,
        look: fn(kit::Link) -> kit::Link,
    ) -> Option<AnyElement> {
        let focus = self.link.clone()?;
        self.linked.set(true);
        let link = look(kit::Link::object(row_id("link", &self.name), words, to)).cut();
        let link = link.keyboard(focus, None, None).on_click(press(act, room));
        Some(in_row(link).into_any_element())
    }
}

fn row_id(part: &str, name: &str) -> ElementId {
    ElementId::Name(format!("screen-row-{part}-{name}").into())
}

fn press(
    act: RowAct,
    room: &Room,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let act = room.on(move |root, _, window, cx| act(root, window, cx));
    move |event, window, cx| {
        cx.stop_propagation();
        act(event, window, cx);
    }
}

fn in_row(control: impl IntoElement) -> gpui::Div {
    kit::row_control(div().flex().min_w_0()).child(control)
}

impl Room<'_, '_> {
    /// The rows of `items`, worked out again only when `source` or the size of the tile changed.
    /// Only a short list has no `source`.
    fn laid(
        &mut self,
        source: Option<Revision>,
        items: impl FnOnce(&Self) -> Vec<(String, Pixels)>,
    ) -> Arc<Laid> {
        let size = (self.content_width(), self.body_height);
        let rows = &mut self.state().row_focus;
        rows.size.set(size);
        let key = source.map(|source| (source, rows.size.revision()));
        if let Some(laid) = key.and_then(|key| rows.kept.get(key)) {
            return laid.clone();
        }
        let laid = Laid::of(items(self));
        let rows = &mut self.state().row_focus;
        let laid = match *rows.laid == laid {
            true => rows.laid.clone(),
            false => Arc::new(laid),
        };
        if let Some(key) = key {
            rows.kept.get_or(key, || laid.clone());
        }
        laid
    }

    pub fn rows(
        &mut self,
        source: Option<Revision>,
        items: impl FnOnce(&Self) -> Vec<(String, Pixels)>,
        foot: Option<AnyElement>,
        row: impl Fn(&mut Self, usize, &RowControls) -> RowContent,
    ) -> Body {
        let laid = self.laid(source, items);
        let spans = &laid.spans;
        if self.arranging {
            let mut column = kit::v_flex().w_full();
            for (at, (top, bottom)) in spans.iter().enumerate() {
                if px(*top) >= self.height {
                    break;
                }
                let content = row(self, at, &RowControls::default()).content;
                let line = kit::v_flex().h(px(bottom - top)).flex_none();
                let line = line.justify_center();
                column = column.child(line.child(content));
            }
            return Body::Content(column.into_any_element());
        }
        let foot_height = Density::Read.control() + S;
        let first = spans.first().map_or(0.0, |span| span.1);
        let foot = foot.filter(|_| self.body_height >= px(first) + foot_height);
        let view = self.body_height - if foot.is_some() { foot_height } else { px(0.) };
        // The foot stands under the last row, or at the tile's foot while the rows scroll.
        let all = px(spans.last().map_or(0.0, |span| span.1));
        let short = foot.is_some() && all < view;
        let scroll = self.follow(&laid, view);
        let handles = self.state().row_focus.handles.clone();
        let element = self.key.element_name();
        let drawn = kit::placed_rows(spans, &scroll, f32::from(view), |at| {
            let controls = RowControls {
                focused: handles[at][0].is_focused(self.window),
                name: format!("{element}-{}", laid.ids[at]),
                link: Some(handles[at][2].clone()),
                linked: Cell::default(),
            };
            let given = row(self, at, &controls);
            let height = px(spans[at].1 - spans[at].0);
            self.row(&controls, given, &handles[at], height)
        });
        let id = ElementId::Name(format!("screen-rows-{element}").into());
        let column = kit::scroll_column(id, drawn).tracked(&scroll).ruled(true);
        // The rows' own inset is outside the tile's text edge.
        let column = div().absolute().inset_0().left(-XS).child(column);
        let rows = div().relative().min_h_0().child(column);
        let rows = if short { rows.h(all) } else { rows.flex_1() };
        let foot = foot.map(|foot| {
            let TileKey { grid, tile } = &self.key.tile;
            let id = ElementId::Name(format!("screen-tile-{grid}-{tile}-foot").into());
            let foot = div().id(id).pt(S).flex().items_start().child(foot);
            let foot = foot.flex_none().h(foot_height);
            foot.relative().child(kit::results::keep_clear())
        });
        let column = kit::v_flex().size_full().child(rows).children(foot);
        Body::Fills(column.into_any_element())
    }

    /// The keyboard stays with its row when the rows or their room change.
    fn follow(&mut self, laid: &Arc<Laid>, view: Pixels) -> gpui::ScrollHandle {
        let state = self.root.pages.screen.tab(&self.key, self.cx);
        let (scroll, tile) = (state.body.clone(), state.focus.clone());
        let rows = &mut state.row_focus;
        rows.drawn = true;
        if Arc::ptr_eq(&rows.laid, laid) && rows.view == view {
            return scroll;
        }
        let held = rows.held(self.window, self.cx);
        let was = std::mem::replace(&mut rows.laid, laid.clone());
        rows.view = view;
        if was.ids != laid.ids {
            let mut kept: HashMap<_, _> = was.ids.iter().zip(rows.handles.iter()).collect();
            let new = |_| self.cx.focus_handle().tab_stop(true);
            let mut handles = |id| match kept.remove(id) {
                Some(kept) => kept.clone(),
                None => std::array::from_fn(new),
            };
            rows.handles = Rc::new(laid.ids.iter().map(&mut handles).collect());
        }
        if let Some(at) = held {
            match laid.ids.iter().position(|now| *now == was.ids[at]) {
                Some(at) => rows.reveal(&scroll, at),
                None => self.window.focus(&tile, self.cx),
            }
        }
        scroll
    }

    fn row(
        &mut self,
        controls: &RowControls,
        given: RowContent,
        handles: &Handles,
        height: Pixels,
    ) -> AnyElement {
        let name = controls.name.as_str();
        let menu = row_id("menu", name);
        // The keyboard leaves a control that the row no longer draws.
        let drawn = [
            true,
            given.button.is_some(),
            controls.linked.get(),
            !given.asides.is_empty(),
            given.asides.len() > 1,
        ];
        if (0..5).any(|part| !drawn[part] && handles[part].is_focused(self.window)) {
            self.window.focus(&handles[0], self.cx);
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
            if aside.label.is_empty() {
                gap = XS;
            }
            asides.push(if aside.label.is_empty() && aside.icon.is_none() {
                let open = menu.clone();
                let more = kit::IconButton::more(id, &aside.name)
                    .row_menu(&menu, self.window, self.cx)
                    .track(focus)
                    .blocked(aside.blocked);
                in_row(more.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    kit::menu::open_popup(open.clone(), window, cx);
                }))
            } else {
                in_row(aside.draw(id, focus, self))
            });
        }
        let group = SharedString::from(format!("shortcuts-{name}"));
        let mut parts = handles.iter();
        let fades = given.hover_width.is_some() && !parts.any(|part| part.is_focused(self.window));
        let asides = (!asides.is_empty()).then(|| {
            let asides = kit::h_flex().ml(gap).flex_none().children(asides);
            asides.when(fades, |asides| {
                let shown = asides.opacity(0.);
                shown.group_hover(group.clone(), |style| style.opacity(1.))
            })
        });
        let content = kit::h_flex()
            .id(row_id("words", name))
            .flex_1()
            .min_w_0()
            .when_some(given.text_width, |content, width| content.max_w(width))
            .child(given.content)
            .when_some(given.hover, |content, hover| content.with_tooltip(hover));
        let act = given.act;
        let row = kit::Row::new(row_id("press", name), given.name)
            .steady()
            .focus_handle(&handles[0])
            .selected(controls.focused)
            .height(height)
            .on_click(self.on(move |root, _, window, cx| act(root, window, cx)));
        let row = match given.detail {
            Some((words, cut)) => row.detail(words, cut),
            None => row,
        };
        let button = given.button;
        let button = button.map(|button| button.draw(row_id("act", name), &handles[1], self));
        let row = if given.below {
            let button = button.map(|button| match given.under.is_some() {
                true => in_row(button),
                false => in_row(kit::button::flush_toolbar(button)),
            });
            let line = kit::h_flex().flex_none().gap(XS).children(given.under);
            let line = line.children(button).children(asides);
            let column = kit::v_flex().size_full().items_start();
            row.child(column.child(content.w_full()).child(line))
        } else {
            let row = row.child(content.h_full());
            row.children(button.map(in_row)).children(asides)
        };
        let keys = self.on(move |root, event: &gpui::KeyDownEvent, window, cx| {
            let stroke = &event.keystroke;
            let act = keyed.iter().find(|(key, _)| stroke.key == *key);
            if let Some((_, act)) = act.filter(|_| !stroke.modifiers.modified()) {
                cx.stop_propagation();
                act(root, window, cx);
            }
        });
        let line = div().relative().w_full().h(height).pr(XS);
        let line = line
            .on_key_down(keys)
            .child(row)
            .when_some(given.hover_width, |line, width| {
                line.max_w(width).group(group)
            });
        if given.menu.is_empty() {
            return line.into_any_element();
        }
        let open = kit::menu::is_open(&menu, self.window, self.cx).then(|| {
            let mut layer = kit::LayerMenu::new(menu.clone());
            for choice in given.menu {
                let item = kit::MenuItem::new(choice.label).blocked(choice.blocked);
                let item = choice.hint.into_iter().fold(item, kit::MenuItem::detail);
                let item = if choice.ruled {
                    item.rule_before()
                } else {
                    item
                };
                let act = choice.act;
                let press = self.on(move |root, _, window, cx| act(root, window, cx));
                layer = layer.item(item.on_click(press));
            }
            layer.on_row()
        });
        kit::menu::row_shortcuts(line, menu)
            .children(open)
            .into_any_element()
    }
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

/// Give the row `id` the keyboard, in the tab that comes in front.
pub(super) fn focus_row(
    root: &mut SplatRoot,
    key: &TabKey,
    id: &str,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let state = root.pages.screen.tab(key, cx);
    let rows = &state.row_focus;
    if let Some(at) = rows.laid.ids.iter().position(|row| row == id) {
        rows.reveal(&state.body, at);
        let focus = rows.handles[at][0].clone();
        window.focus(&focus, cx);
    }
}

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
    let Some(next) = command.step(held, rows.handles.len(), 1, false) else {
        return false;
    };
    rows.reveal(&state.body, next);
    let focus = rows.handles[next][0].clone();
    window.focus(&focus, cx);
    true
}
