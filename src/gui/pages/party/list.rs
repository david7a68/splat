//! The party members and the inventory's button: a ribbon, or rows below the ribbon's width.
use super::Stamp;
use crate::design::SaveWord;
use crate::gui::kit::{self, Row, RowIds as _, WithTooltip as _};
use crate::gui::pages::screen::placement;
use crate::gui::theme::{
    HAIRLINE_WIDTH, ICON_SLOT, LIST_MEASURE, M, S, SCROLL_BAR_WIDTH, Type, TypeExt, TypeFace, XS,
    colors,
};
use crate::gui::{SplatRoot, icons};
use crate::matching::choices::ChoiceList;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px, size,
};
use splat_party::combat_sync::SyncState;
use splat_party::party_bar::{Glance, known};
use std::ops::Range;
use uuid::Uuid;

const CARD_MIN: Pixels = px(154.);
const INVENTORY: &str = "Party inventory";
const COMPARE: &str = "Compare";
const LAST_READ: &str = "Last read";
/// The width of the buttons after the cards. Compare alone gives its words to the cards of a
/// narrow page.
const VIEWS: Pixels = px(96.);
const VIEW_ICON: Pixels = px(28.);

#[derive(Default)]
pub(crate) struct Ribbon {
    keys: kit::KeyList,
    index: kit::KeptIndex,
    choices: ChoiceList<String>,
    choices_of: Option<Stamp>,
    /// The current member when the list drew last. Another one comes into view and gets the keys.
    drawn: Option<String>,
}

impl Ribbon {
    pub(crate) fn reset(&mut self) {
        self.keys.reset();
        self.drawn = None;
    }

    /// Also before the members drew for the first time.
    pub(super) fn focus(&mut self, window: &mut Window, cx: &mut gpui::App) {
        let focus = self.keys.focus_handle(cx);
        window.focus(&focus, cx);
    }

    #[cfg(test)]
    pub(super) fn focus_handle(&mut self, cx: &gpui::App) -> gpui::FocusHandle {
        self.keys.focus_handle(cx)
    }
}

/// The room for the cards, and how many show whole.
pub(super) struct Fit {
    shared: bool,
    views: Pixels,
    room: Pixels,
    page: usize,
}

impl Fit {
    pub(super) fn of(root: &SplatRoot, width: Pixels) -> Self {
        let shared = root.app.settings.campaign_session().1.is_some()
            && root.app.party.reader.local_scope().is_some();
        let views = if shared || width >= px(960.) {
            VIEWS
        } else {
            VIEW_ICON
        };
        let room = (width - views).max(px(1.));
        let page = ((room / CARD_MIN).floor() as usize).max(1);
        Self {
            shared,
            views,
            room,
            page,
        }
    }

    pub(super) fn hides(&self, count: usize) -> bool {
        count > self.page
    }
}

pub(super) fn list(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let fit = Fit::of(root, width);
    let room = fit.room;
    let current = root.app.party.current().map(|member| member.to_string());
    let (glances, sources) = super::read(root);
    let state = &mut root.pages.party.members;
    kit::pane_step::list_home(state.keys.focus_handle(cx), window, cx);
    let ids = |glances: &Vec<Glance>| glances.iter().map(|g| Some(g.id.clone().into())).collect();
    let index = state.index.of(&glances, ids);
    let count = index.len();
    let narrow = super::narrow(width);
    let row = Type::Numeral.line_px() + Type::Small.line_px() + XS + S;
    let page = match narrow {
        true => state.keys.page(row, 8),
        false => fit.page.min(count.max(1)),
    };
    let step = (room / page as f32).min(px(320.));
    let lines = Type::Name.line_px() + Type::Numeral.line_px() + Type::Small.line_px() * 2.;
    let height = lines + XS * 3.;
    // With room for the bar from the start, a new member moves nothing below. The cards give it from
    // their edges, so the sheet has the same height as without a bar.
    let body = height + SCROLL_BAR_WIDTH;
    let changed = state.drawn != current;
    state.drawn.clone_from(&current);
    let (opened, ids) = (index.clone(), index.clone());
    let keys = kit::Keys::new(
        count,
        page,
        |root: &mut SplatRoot| &mut root.pages.party.members.keys,
        move |_| ids.clone(),
        move |root, at, _, cx| {
            let id = opened.id(at);
            id.is_some_and(|id| super::open_member(root, id.to_string(), cx))
        },
    )
    .start_at(current.clone())
    .with_reader(
        !narrow
            && (root.pages.party.inventory.shown.is_none()
                || root.app.party.selected_sheet().is_some()),
        |_| true,
    )
    .commands(commands)
    .menus_on(|id| id.parse::<Uuid>().is_ok());
    let row_now = current.as_deref().and_then(|id| index.row_of(id));
    if changed && let Some(at) = row_now {
        keys.set_active(root, at);
    }
    const NAME: (&str, &str) = ("party_members_list", "Party members");
    if narrow {
        let row_keys = keys.clone();
        let draw = move |root: &mut SplatRoot,
                         range: Range<usize>,
                         window: &mut Window,
                         cx: &mut Context<_>| {
            let member = |at| Member::of(root, &glances[at]);
            let one = |at| member(at).row((width, row), (&row_keys, at), window, cx);
            range.map(one).collect::<Vec<_>>()
        };
        let rows = keys.fill(NAME.0, NAME.1, root, cx.processor(draw), cx);
        let buttons = views(root, fit.shared).into_iter();
        let buttons = buttons.map(|(words, icon, _, press)| {
            let button = kit::Button::quiet(view_id(words), words).icon(icon);
            button.on_click(kit::clicked(cx, press))
        });
        let buttons: Vec<_> = buttons.collect();
        let line = line(buttons, root, width, window, cx).pb(S);
        let page = kit::v_flex().size_full().child(line);
        return page
            .children(
                sources
                    .common
                    .label()
                    .map(|from| super::source_line(from).pb(XS)),
            )
            .child(div().flex_1().min_h_0().child(rows))
            .into_any_element();
    }
    let card = |root: &mut SplatRoot, at: usize, window: &Window, cx: &mut Context<SplatRoot>| {
        Member::of(root, &glances[at]).card((step, height), (&keys, at), window, cx)
    };
    let line = match count {
        // The form of the first character stands below, where it stays after its first save.
        0 => {
            let words = kit::help(super::NO_CHARACTERS);
            kit::h_flex().h_full().child(words).into_any_element()
        }
        _ => keys.strip(NAME, root, (room, step), card, window, cx),
    };
    let views = views(root, fit.shared);
    let place = size(fit.views, body / views.len().max(1) as f32);
    let shown = !views.is_empty();
    let views = views
        .into_iter()
        .map(|view| view_button(view, place, window, cx));
    let views = kit::v_flex()
        .w(fit.views)
        .flex_none()
        .border_l(HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .children(views.collect::<Vec<_>>());
    kit::h_flex()
        .w_full()
        .flex_none()
        .h(body)
        .child(div().w(room).h_full().flex_none().child(line))
        .children(shown.then_some(views))
        .into_any_element()
}

type Press = fn(&mut SplatRoot);

/// What opens in the place of the sheet: the comparison, from two characters, and the shared
/// inventory.
fn views(root: &SplatRoot, shared: bool) -> Vec<(&'static str, &'static str, bool, Press)> {
    let party = &root.pages.party;
    let compare = (
        COMPARE,
        icons::COMPARE,
        party.comparing,
        super::compare::toggle as Press,
    );
    let inventory: Press = |root| {
        if root.app.inventory_selected() {
            root.app.party.reader.inventory.close();
        } else {
            root.pages.party.comparing = false;
            root.app.open_party_inventory();
        }
    };
    let open = root.app.inventory_selected() && !party.comparing;
    let inventory = shared.then_some((INVENTORY, icons::LOOT, open, inventory));
    let compare = (root.app.party.member_count() > 1).then_some(compare);
    compare.into_iter().chain(inventory).collect()
}

fn view_id(words: &str) -> &'static str {
    match words {
        COMPARE => "party-compare",
        _ => "party-shared",
    }
}

fn view_button(
    (words, icon, open, press): (&'static str, &'static str, bool, Press),
    place: gpui::Size<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let id = view_id(words);
    let room = place.width == VIEWS;
    let focus = kit::focus::own_stop(&id.into(), window, cx);
    let button = kit::h_flex()
        .id(id)
        .w_full()
        .h(place.height)
        .px(XS)
        .gap(XS)
        .flex_none()
        .cursor_pointer()
        .hover(|s| s.bg(c.hover))
        .relative()
        .when(open, kit::selected_look)
        .aria_toggled(open.into())
        .child(kit::icon(icon, Type::Body, c.muted))
        .map(|button| {
            if room {
                button.child(kit::text(Type::Strong, c.text, words).flex_1().min_w_0())
            } else {
                let focused = kit::link_card::keyboard_on(&focus, window);
                kit::button::visual_hint(button.justify_center(), words.into(), focused)
            }
        })
        .on_click(kit::clicked(cx, press));
    let button = kit::focus::tab_stop(button, &focus, kit::focus::Ring::Border, window, cx);
    let button = kit::named_target(button, gpui::Role::Button, words);
    kit::target(button, format!("id:{id}")).into_any_element()
}

const DELETE: &str = "Delete character";
/// D&D Beyond says who is in a linked party.
const LEAVES_THERE: &str =
    "Remove this character from the D&D Beyond campaign, then refresh the party.";

fn commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Ok(id) = id.parse::<Uuid>() else {
        let member = id.to_owned();
        let copy = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
            copy_details(root, &member, window, cx);
        };
        let copy = kit::RowCommand::menu("Copy sheet details", copy);
        let sheet = root.app.party.sheet(id);
        let pin = sheet.and_then(|it| placement::pin_command(root, it.definition.splat_id));
        let copy = sheet.is_some().then_some(copy);
        let url = format!("https://www.dndbeyond.com/characters/{id}");
        let site = kit::RowCommand::menu("Open on D&D Beyond", move |_, _, cx| cx.open_url(&url));
        let delete = kit::RowCommand::keyed(kit::RowAction::Delete, DELETE, |_, _, _| {});
        let delete = delete.blocked(Some(LEAVES_THERE));
        return pin
            .into_iter()
            .chain([site])
            .chain(copy)
            .chain([delete])
            .collect();
    };
    let by_hand = &root.app.party.by_hand;
    let unsaved = by_hand.delete_blocker(id);
    let delete = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
        root.app.party.by_hand.delete(id);
        cx.notify();
    };
    let pin = placement::pin_command(root, id);
    let Some(member) = by_hand.member(id) else {
        return pin.into_iter().collect();
    };
    let rename = kit::RowCommand::rename(move |root: &mut SplatRoot, _, cx| {
        if root.app.party.by_hand.member(id).is_some()
            && super::open_member(root, id.to_string(), cx)
        {
            root.pages.party.focus_name = true;
        }
    });
    let mut commands: Vec<_> = pin.into_iter().chain([rename]).collect();
    if let Some(campaign) = root.app.campaigns.active_campaign() {
        let path = campaign.path.join(&member.path);
        if let Some(index) = root.app.lookup.index()
            && let Some(at) = index.campaign_file(campaign.id, &member.path)
        {
            commands.push(kit::RowCommand::copy(
                id.to_string().into(),
                index.link_to(at),
                |root: &mut SplatRoot| &mut root.pages.party.members.keys,
            ));
        }
        commands.extend(kit::OpenFile::commands(path));
    }
    commands.push(kit::RowCommand::keyed(kit::RowAction::Delete, DELETE, delete).blocked(unsaved));
    commands
}

/// What the import made of a sheet, for a report. The DM can change none of it here.
fn copy_details(root: &mut SplatRoot, id: &str, window: &mut Window, cx: &mut gpui::App) {
    let party = &root.app.party;
    let Some(record) = party.sheet(id) else {
        return;
    };
    let mut lines = splat_party_page::technical(record);
    let folder = party.reader.campaign_path();
    let path = folder.map(|folder| record.campaign_path(folder));
    lines.extend(path.map(|path| format!("Campaign copy: {}", path.display())));
    let keys = &mut root.pages.party.members.keys;
    keys.copy_link(id.to_owned().into(), lines.join("\n"), window, cx);
}

struct Member<'a> {
    glance: &'a Glance,
    summary: String,
    /// The class and the level in the card's few letters: `Fighter 6`.
    class: String,
    source: Option<String>,
    conditions: Vec<String>,
    attention: Option<kit::Status>,
    failed_age: Option<String>,
    kind: Option<&'static str>,
    selected: bool,
    unsaved: bool,
}

impl<'a> Member<'a> {
    fn of(root: &SplatRoot, glance: &'a Glance) -> Self {
        let party = &root.app.party;
        let by_hand = glance
            .id
            .parse()
            .ok()
            .and_then(|id| party.by_hand.member(id));
        let record = party.sheet(&glance.id);
        let id = by_hand.map(|member| member.id);
        let id = id.or_else(|| Some(record?.definition.splat_id));
        let conditions = id
            .map(|id| super::conditions(root, id, record))
            .unwrap_or_default();
        let conflict = party.combat_for(&glance.id);
        let conflict = conflict.is_some_and(|sync| matches!(sync.state(), SyncState::Conflict));
        let source = if conflict && glance.hp_from.words().is_none() {
            Some("HP from the last full sheet".to_owned())
        } else {
            glance.source_label(false)
        };
        let class = match (by_hand, record) {
            (Some(member), _) => {
                let level = member.facts.level.map(|level| level.to_string());
                Some((member.facts.class.clone(), level))
            }
            (_, Some(record)) => {
                let level = record.character.level.to_string();
                Some((splat_party_page::classes(record), Some(level)))
            }
            _ => None,
        };
        let not_read = || "Not read yet".to_owned();
        let (summary, class) = match class {
            None => (not_read(), not_read()),
            Some((class, level)) => {
                let summary = splat_party_page::classes_and_level(&class, level.as_ref());
                let short = level.filter(|_| !class.is_empty());
                let short = short.map(|level| format!("{class} {level}"));
                (summary.clone(), short.unwrap_or(summary))
            }
        };
        let fault = party.sheet_fault(&glance.id);
        let attention = fault.map(|why| kit::Status::new(icons::ERROR, why, colors().result.error));
        Self {
            glance,
            summary,
            class,
            source,
            conditions,
            attention: attention.or_else(|| attention_for_sync(root, &glance.id)),
            failed_age: fault.and(record).map(splat_party::party::record_age),
            kind: match by_hand {
                Some(member) if member.form.guest => Some("Guest"),
                Some(_) if !party.reader.members.is_empty() => Some("By hand"),
                _ => None,
            },
            // The comparison has all of them in the place of one sheet.
            selected: !root.pages.party.comparing
                && party.current().is_some_and(|member| member.is(&glance.id)),
            unsaved: by_hand.is_some_and(|member| party.by_hand.dirty_for(member.id)),
        }
    }

    fn details(&self) -> Vec<String> {
        let mut words: Vec<_> = self.kind.map(str::to_owned).into_iter().collect();
        words.push(self.summary.clone());
        words.extend(self.conditions.iter().cloned());
        words.extend(self.glance.facts().into_iter().take(3));
        words.extend(self.source.clone());
        words
    }

    fn words(&self) -> String {
        let mut words = vec![self.glance.name.clone()];
        words.extend(self.attention.iter().map(|status| status.word.to_string()));
        words.extend(
            self.failed_age
                .as_ref()
                .map(|age| format!("{LAST_READ} {age}")),
        );
        words.extend(self.unsaved.then(|| SaveWord::Unsaved.words().to_owned()));
        words.extend(self.details());
        words.join(" · ")
    }

    fn part(&self, part: &str) -> String {
        format!("{} {part}", self.glance.name)
    }

    /// The line under the name and, when the last read needs that line, the condition to put
    /// beside the name. The hint has every detail.
    fn subtitle(&self, room: Pixels, window: &Window) -> (gpui::Div, Option<gpui::Div>) {
        let c = colors();
        let status = self.attention.as_ref();
        let width = |words: &str| kit::measure::width(window, Type::Small, words);
        let age = self.failed_age.as_deref();
        let icon = status.map_or(Pixels::ZERO, |it| {
            kit::measure::icon_width(window, Type::Small, &it.icon) + S
        });
        let read = age.map_or(Pixels::ZERO, |age| width(LAST_READ) + XS + width(age) + XS);
        let mut left = room - icon - read;
        let mut shows = |needed: Pixels, always: bool| {
            let shows = always || needed <= left;
            left -= if shows { needed + S } else { Pixels::ZERO };
            shows
        };
        let small = |color, words: &str| kit::text::one_line(Type::Small, color, words.to_owned());
        let quiet = |words: &str| small(c.muted, words).min_w_0();
        let forms = self.glance.condition_forms();
        let condition = |words: &str| {
            let words = small(c.participant.condition, words).min_w_0();
            kit::target(words, self.part("conditions"))
        };
        let below = forms
            .iter()
            .enumerate()
            .find(|(at, words)| shows(width(words), age.is_none() && at + 1 == forms.len()));
        let (conditions, beside) = match below {
            Some((_, words)) => (Some(condition(words)), None),
            None => (
                None,
                forms
                    .last()
                    .map(|words| condition(words).max_w(room * 0.5).flex_none()),
            ),
        };
        // For a failed read, reserve the warning and the age before the class.
        let usual = age.is_none() && shows(width(&self.class), conditions.is_none());
        let attention = status.map(|status| {
            let named = shows(width(&status.word) - icon, false);
            let color = status.icon_color.unwrap_or(status.color);
            let icon = div().icon_font(Type::Small).text_color(color);
            kit::h_flex()
                .flex_none()
                .gap(XS)
                .children((!named).then(|| icon.child(status.icon.clone())))
                .children(named.then(|| small(status.color, &status.word)))
                .children(age.map(|_| quiet(LAST_READ)))
                .children(age.map(&quiet))
        });
        let class = (usual || (age.is_some() && shows(width(&self.class), false)))
            .then(|| quiet(&self.class));
        let kind = self.kind.filter(|kind| shows(width(kind), false));
        let source = self
            .source
            .as_ref()
            .filter(|words| shows(width(words), false));
        let subtitle = kit::h_flex()
            .h(Type::Small.line_px())
            .gap(S)
            .whitespace_nowrap()
            .children(conditions)
            .children(class)
            .children(kind.map(quiet))
            .children(attention)
            .children(source.map(|words| quiet(words)));
        (subtitle, beside)
    }

    fn health(&self, room: Pixels) -> gpui::Div {
        let c = colors();
        let g = self.glance;
        let small = |color, words: String| kit::text(Type::Small, color, words).flex_none();
        let hp = kit::hp::readout(g.hp, g.max_hp).temp(g.temp, room >= px(230.));
        let hp = div().flex_none().child(hp);
        let named = (g.temp == 0 && room >= px(156.)) || room >= px(190.) || g.hp == Some(0);
        let state = kit::hp::word(g.hp, g.max_hp).map(|(icon, word, color)| {
            if named {
                small(color, word.to_owned())
            } else {
                kit::icon(icon, Type::Small, color)
            }
        });
        let ac = small(c.muted, format!("AC {}", known(g.ac)));
        kit::h_flex()
            .w_full()
            .gap(XS)
            .child(kit::target(hp, self.part("HP")))
            .children(state)
            .child(div().flex_1())
            .child(kit::target(ac, self.part("AC")))
    }

    fn who(&self, room: Pixels, window: &Window) -> gpui::Div {
        let g = self.glance;
        let title = kit::list::title(g.name.clone(), self.selected, &[]).min_w_0();
        let (subtitle, beside) = self.subtitle(room, window);
        let name = kit::h_flex()
            .gap(XS)
            .child(kit::portrait(g.portrait.as_deref(), &g.name, ICON_SLOT))
            .child(kit::target(title, self.part("name")))
            .children(beside)
            .children(self.unsaved.then(|| kit::unsaved_mark("party-row-unsaved")));
        let who = kit::v_flex().min_w_0().whitespace_nowrap();
        who.child(name).child(subtitle)
    }

    fn numbers(&self, room: Pixels) -> gpui::Div {
        let c = colors();
        let g = self.glance;
        let known_now = [g.hp, g.max_hp, g.ac, g.perception, g.insight, g.spell_dc];
        if !g.by_hand && known_now.iter().all(Option::is_none) {
            // The line under the name says `Not read yet`. The name keeps its place.
            let lines = Type::Numeral.line_px() + Type::Small.line_px();
            return div().h(lines + kit::hp::BAR_HEIGHT);
        }
        let stats = [("PP", g.perception), ("Ins", g.insight), ("DC", g.spell_dc)];
        let stats = stats.map(|(word, value)| {
            let words = format!("{word} {}", known(value));
            let words = kit::text::one_line(Type::Small, c.text, words);
            kit::target(words.min_w_0(), self.part(word))
        });
        kit::v_flex()
            .whitespace_nowrap()
            .child(self.health(room))
            .child(kit::hp::bar(g.hp, g.max_hp, g.temp, room))
            .child(kit::h_flex().w_full().justify_between().children(stats))
    }

    fn button(
        &self,
        height: Pixels,
        (keys, at): (&kit::Keys<SplatRoot>, usize),
        cx: &mut Context<SplatRoot>,
    ) -> Row {
        let id = format!("party-member-{}", self.glance.id);
        Row::new(ElementId::Name(id.into()), self.words())
            .height(height)
            .selected(self.selected)
            .bind(keys, at, cx.weak_entity())
    }

    /// Who, and beside it the numbers.
    fn row(
        &self,
        (width, height): (Pixels, Pixels),
        at: (&kit::Keys<SplatRoot>, usize),
        window: &Window,
        cx: &mut Context<SplatRoot>,
    ) -> kit::list::Item {
        let room = (width * 0.5).clamp(CARD_MIN, px(320.));
        // The list reserves a menu slot and a scroll bar. The ribbon only reserves a
        // menu on cards that have one.
        let who = kit::KeyList::menu_row_width(width) - S * 3. - room;
        let button = self
            .button(height, at, cx)
            .child(self.who(who, window).flex_1());
        let button = button.child(self.numbers(room).w(room).flex_none());
        let place = self.hinted(div());
        button.wrap(move |button| place.child(button))
    }

    fn card_room(&self, width: Pixels) -> Pixels {
        let menu = match self.glance.by_hand {
            true => kit::IconButton::SIZE,
            false => Pixels::ZERO,
        };
        (width - S * 2. - menu).max(Pixels::ZERO)
    }

    fn hinted(&self, frame: gpui::Div) -> gpui::Stateful<gpui::Div> {
        let id = format!("party-card-{}", self.glance.id);
        frame.id(SharedString::from(id)).with_tooltip(self.words())
    }

    fn card(
        &self,
        (width, height): (Pixels, Pixels),
        at: (&kit::Keys<SplatRoot>, usize),
        window: &Window,
        cx: &mut Context<SplatRoot>,
    ) -> kit::list::Item {
        let room = self.card_room(width);
        let column = kit::v_flex().w_full().child(self.who(room, window));
        let column = column.child(self.numbers(room));
        // A card without the menu button needs no room for it.
        let button = self.button(height, at, cx).only_words(!self.glance.by_hand);
        let button = button.child(column);
        let edge = div()
            .absolute()
            .right_0()
            .top(XS)
            .bottom(XS)
            .w(HAIRLINE_WIDTH)
            .bg(colors().hairline);
        let place = self.hinted(div().relative());
        button.wrap(move |button| place.child(button).child(edge))
    }
}

fn attention_for_sync(root: &SplatRoot, id: &str) -> Option<kit::Status> {
    let c = colors();
    let party = &root.app.party;
    if party.reader.conflicts.contains_key(id) {
        let status = kit::Status::new(icons::WARN, "Local edits", c.result.warning);
        return Some(status);
    }
    match party.combat_for(id)?.state() {
        SyncState::Off | SyncState::Matching => None,
        state => Some(kit::Status::of(&crate::encounter_run::view::sync_status(
            state,
        ))),
    }
}

/// The first line of a narrow page: its buttons, the switch, then the way to each member.
pub(super) fn line(
    buttons: Vec<kit::Button>,
    root: &mut SplatRoot,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let sync = super::sync_switch(root, cx);
    let used = buttons.iter().map(|button| button.width(window));
    let used = used.chain(sync.iter().map(|sync| sync.width(window)));
    let left = used.fold(room, |left, width| left - width - M);
    let jump = root.app.party.has_members();
    let jump = jump.then(|| self::jump(root, left >= px(180.), window, cx).0);
    kit::h_flex()
        .gap(M)
        .child(kit::button::flush_line(buttons))
        .children(sync.map(|sync| div().flex_none().child(sync)))
        .child(div().flex_1())
        .children(jump)
}

/// The picker of a member, and its width. Without `words` it shows the number alone.
pub(super) fn jump(
    root: &mut SplatRoot,
    words: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Pixels) {
    const PICKER: &str = "party-find-member";
    let glances = super::glances(root);
    let stamp = super::stamp(root);
    if kit::menu::is_open(&PICKER.into(), window, cx)
        && root.pages.party.members.choices_of != Some(stamp)
    {
        let choices = ChoiceList::new(glances.iter().map(|glance| {
            let details = Member::of(root, glance).details().join(" · ");
            (
                glance.id.clone(),
                format!("{} · {details}", glance.name),
                None,
            )
        }));
        root.pages.party.members.choices = choices;
        root.pages.party.members.choices_of = Some(stamp);
    }
    let n = glances.len();
    let (label, width) = match words {
        true => (format!("Find member · {n}"), px(154.)),
        false => (n.to_string(), px(54.)),
    };
    let picker = kit::Picker::new(PICKER, "Find a party member", members(), cx)
        .chosen(label, root.app.party.current().map(|id| id.to_string()))
        .width(width)
        .choices_width(LIST_MEASURE)
        .search_name("Find a character, class or condition")
        .on_pick(|root, pick, _, cx| {
            if let kit::Pick::Row(id) = pick {
                root.pages.party.members.reset();
                super::open_member(root, id, cx);
            }
            kit::Answer::Took
        });
    let icon = kit::icon(icons::SEARCH, Type::Body, colors().muted);
    let whole = width + XS + kit::measure::icon_width(window, Type::Body, icons::SEARCH);
    let picker = kit::h_flex().gap(XS).child(icon).child(picker);
    (picker.into_any_element(), whole)
}

fn members() -> impl kit::PickerSource<SplatRoot, Key = String> {
    kit::picker::Indexed::new(|root: &SplatRoot| {
        let ribbon = &root.pages.party.members;
        let stamp = ribbon
            .choices_of
            .filter(|stamp| *stamp == super::stamp(root))?;
        Some((stamp, &ribbon.choices))
    })
    .row_at(|root, at| {
        let glance = &super::glances(root)[at];
        let facts = Member::of(root, glance).details();
        kit::PickerRow {
            key: glance.id.clone(),
            words: glance.name.clone().into(),
            detail: Some(kit::picker::Detail::Words(facts.join(" · ").into())),
        }
    })
}
