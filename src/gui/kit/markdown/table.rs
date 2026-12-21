//! A table: columns as wide as their words, shrunk toward the longest word. One that still does
//! not fit scrolls sideways beside its fixed first column. In the editor its cells are open.
use super::parse::{Cell as Words, Table};
use super::source::{BlockSource, Editable, Look, Recorder, control};
use super::{draw::runs, select, words};
use crate::gui::icons;
use crate::gui::kit::{self, flex_row, menu, v_flex};
use crate::gui::theme::{
    FOCUS_WIDTH, HAIRLINE_WIDTH, M, MIN_TARGET, RADIUS_CONTROL, SCROLL_BAR_WIDTH, Type, TypeExt,
    TypeFace, XS, colors,
};
use gpui::{
    AnyElement, App, Bounds, ContentMask, Display, Div, Element, ElementId, EntityId,
    FlexDirection, GlobalElementId, InspectorElementId, IntoElement, LayoutId, MouseButton,
    ParentElement, Pixels, SharedString, Style, Styled, StyledText, TextRun, Window, div, point,
    prelude::*, px,
};
use splat_content_ui::note_editor::table::{Cell, Delete, Insert, Table as Grid};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

pub(crate) enum Action {
    Insert(Insert),
    Delete(Delete),
    Source,
    Fallback,
}

type Act = Rc<dyn Fn(Cell, Action, &mut Window, &mut App)>;
type Owner = (EntityId, splat_content_ui::note_editor::Revision);

pub(crate) struct Editor {
    pub owner: Owner,
    pub active: Option<Cell>,
    pub input_height: Pixels,
    pub reveal: bool,
    pub act: Act,
}

pub(crate) fn menu_id(owner: Owner, cell: Cell) -> ElementId {
    let Cell { table, row, column } = cell;
    SharedString::from(format!("table-{owner:?}-{table}-{row}-{column}")).into()
}

const INSERTIONS: [(Insert, &str, &str); 4] = [
    (Insert::Above, "up", "Insert row above"),
    (Insert::Below, "down", "Insert row below"),
    (Insert::Left, "left", "Insert column left"),
    (Insert::Right, "right", "Insert column right"),
];

pub(crate) fn insertion(key: &str) -> Option<Insert> {
    let found = INSERTIONS.into_iter().find(|(_, arrow, _)| *arrow == key);
    found.map(|(how, ..)| how)
}

pub(crate) fn cell_menu(
    mut layer: menu::LayerMenu,
    cell: Cell,
    editor: &Editor,
    rectangular: bool,
    columns: usize,
    separate: bool,
) -> menu::LayerMenu {
    let item = |label: &'static str, action: fn(Insert, Delete) -> Action, how, delete| {
        let act = editor.act.clone();
        menu::MenuItem::new(label)
            .on_click(move |_, window, cx| act(cell, action(how, delete), window, cx))
    };
    for (how, key, label) in INSERTIONS {
        let item = item(label, |how, _| Action::Insert(how), how, Delete::Row)
            .key(kit::Chord::CtrlAlt(key).words())
            .blocked(how.blocked(cell, rectangular));
        layer = layer.item(match separate && how == Insert::Above {
            true => item.rule_before().heading_before("Table"),
            false => item,
        });
    }
    let row = (cell.row == 0).then_some("Keep the header row.");
    let column = match rectangular {
        false => Some("Edit uneven rows as source."),
        true => (columns == 1).then_some("Keep at least one column."),
    };
    let delete = |label, delete| item(label, |_, how| Action::Delete(how), Insert::Above, delete);
    let source = item(
        "Edit table as source",
        |_, _| Action::Source,
        Insert::Above,
        Delete::Row,
    );
    layer
        .item(delete("Delete row", Delete::Row).rule_before().blocked(row))
        .item(delete("Delete column", Delete::Column).blocked(column))
        .item(source.rule_before())
}

const TABLE_GROUP: &str = "editable-table";
const CELL_GROUP: &str = "table-cell";
/// The space between columns.
pub(crate) const TABLE_GAP: Pixels = M;
pub(crate) const MORE_COLUMNS: &str = "More columns: scroll sideways or use Shift+wheel.";

/// The room a cell gives to its insert buttons.
fn buttons(row: usize, column: usize) -> Pixels {
    MIN_TARGET * (usize::from(row == 0) + usize::from(column == 0)) as f32
}

/// The edge under the pointer's insert button: whether it is a row's, and where.
type Preview = Rc<std::cell::Cell<Option<(bool, Pixels)>>>;

/// An insert button in a cell, or with a `strip` along the whole table, above its scroll bar.
fn plus(
    preview: &Preview,
    editor: &Editor,
    recorder: &Recorder,
    cell: Cell,
    how: Insert,
    strip: Option<Pixels>,
) -> AnyElement {
    let c = colors();
    let (whole, down) = (strip.is_some(), how == Insert::Below);
    let name = SharedString::from(match (whole, down) {
        (true, true) => "Add row".to_owned(),
        (true, false) => "Add column".to_owned(),
        (false, true) => format!("Insert row below row {}", cell.row + 1),
        (false, false) => format!("Insert column to the right of column {}", cell.column + 1),
    });
    let mark = match (whole || cell.row > 0 || cell.column > 0, down) {
        (true, _) => "+",
        (false, true) => "+↓",
        (false, false) => "+→",
    };
    let shown = whole
        && editor
            .active
            .is_some_and(|active| active.table == cell.table);
    let group = if whole { TABLE_GROUP } else { CELL_GROUP };
    let (act, preview) = (editor.act.clone(), preview.clone());
    let button = div()
        .id(SharedString::from(format!(
            "{:?}-{cell:?}-{how:?}-{whole}",
            editor.owner
        )))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(MIN_TARGET)
        .ty(Type::Small)
        .text_color(c.muted)
        .cursor_pointer()
        .rounded(RADIUS_CONTROL)
        .role(gpui::Role::Button)
        .aria_label(name.clone())
        .when(!shown, |button| {
            button
                .invisible()
                .group_hover(group, |style| style.visible())
        })
        .when_some(strip, |button, bar| {
            let button = button.bg(c.selected).absolute();
            if down {
                button.bottom(bar).left_0().right(MIN_TARGET).w_auto()
            } else {
                button.right_0().top_0().bottom(MIN_TARGET + bar).h_auto()
            }
        })
        .hover(move |style| style.bg(c.selected).text_color(c.accent))
        .child(kit::on_prepaint(move |bounds, window, _| {
            let pointer = window.mouse_position();
            if bounds.contains(&pointer) && window.content_mask().bounds.contains(&pointer) {
                let edge = match (whole, down) {
                    (true, true) => bounds.top(),
                    (true, false) => bounds.left(),
                    (false, true) => bounds.bottom(),
                    (false, false) => bounds.right(),
                };
                preview.set(Some((down, edge)));
            }
        }))
        .tooltip(kit::tooltip::tip(name.clone()))
        .on_click(move |_, window, cx| act(cell, Action::Insert(how), window, cx))
        .child(mark);
    kit::target(control(button, Some(&recorder.presses)), name).into_any_element()
}

/// A table laid out for a width.
pub(super) struct Laid {
    pub grid: Option<Grid>,
    /// Its columns and the gaps between them.
    pub width: Pixels,
    pub widths: Vec<Pixels>,
    heights: Vec<Pixels>,
    pub scrolls: bool,
    /// The room for the dice mark before the first column's words.
    slot: Pixels,
}

fn role(row: usize) -> Type {
    if row == 0 {
        Type::StatLabel
    } else {
        Type::Stat
    }
}

fn cell_runs(cell: Option<&Words>, row: usize) -> Vec<TextRun> {
    let Some(Words { words, .. }) = cell else {
        return Vec::new();
    };
    if !words.looks.is_empty() || words.text.is_empty() {
        return runs(&words.looks);
    }
    let (len, font, color) = (words.text.len(), role(row).font(), colors().text);
    vec![TextRun {
        len,
        font,
        color,
        ..TextRun::default()
    }]
}

fn sum(widths: &[Pixels]) -> Pixels {
    widths.iter().fold(px(0.0), |all, width| all + *width)
}

/// Fit the columns to `available`. An open table keeps its `previous` widths while the DM types,
/// except where a new word would be cut off.
pub(super) fn lay_out(
    table: &Table,
    available: Pixels,
    window: &Window,
    grid: Option<Grid>,
    previous: Option<&[Pixels]>,
) -> Laid {
    let edit = grid.is_some();
    let available = if edit {
        available - MIN_TARGET
    } else {
        available
    };
    let count = table.columns;
    let measure = |text: &str| kit::measure::width(window, Type::StatLabel, text) + XS;
    let inset = |row, column| {
        if edit {
            buttons(row, column) + XS * 2.0
        } else {
            px(0.0)
        }
    };
    let (mut natural, mut floor) = (vec![px(1.0); count], vec![px(1.0); count]);
    for row in 0..table.rows.len() {
        for at in 0..count {
            let (text, inset) = (table.text(row, at), inset(row, at));
            let whole = measure(text) + inset;
            let longest = text.split_whitespace().map(|word| measure(word) + inset);
            let mut least = longest.fold(floor[at], Pixels::max);
            if edit {
                least = least.max(MIN_TARGET + inset);
            }
            if row == 0 && previous.is_none() {
                least = least.max(whole);
            }
            floor[at] = least;
            natural[at] = natural[at].max(whole).max(least);
        }
    }
    let gaps = TABLE_GAP * count.saturating_sub(1) as f32;
    let room = (available - gaps - XS).max(px(1.0));
    let (total, floors) = (sum(&natural), sum(&floor));
    let mut widths: Vec<Pixels> = if let Some(held) = previous {
        held.iter()
            .zip(&floor)
            .map(|(width, floor)| (*width).max(*floor))
            .collect()
    } else if total <= room {
        natural
    } else {
        let share = ((room - floors) / (total - floors).max(px(1.0))).max(0.0);
        let shrunk = natural.iter().zip(&floor);
        shrunk
            .map(|(natural, floor)| *floor + (*natural - *floor) * share)
            .collect()
    };
    let mut slot = px(0.0);
    if table.rolls.is_some() {
        let dice = kit::measure::shaped(window, Type::icons(), Type::Stat.size_px(), icons::DICE);
        slot = (dice + kit::measure::width(window, Type::Stat, " ").max(px(3.0))).ceil();
        for row in 0..table.rows.len() {
            let words = kit::measure::width(window, role(row), table.text(row, 0));
            widths[0] = widths[0].max(words + slot + XS);
        }
    }
    let height = |row: usize| {
        let lines = |at: usize| {
            let width = widths[at] - inset(row, at) - if at == 0 { slot } else { px(0.0) };
            let runs = cell_runs(table.cell(row, at), row);
            kit::measure::lines(table.text(row, at), role(row), &runs, width, window)
        };
        let tallest = (0..count).map(lines).max().unwrap_or(1);
        role(row).line_px() * tallest as f32 + XS * 2.0 + HAIRLINE_WIDTH
    };
    let heights = (0..table.rows.len()).map(height).collect();
    let width = sum(&widths) + gaps;
    Laid {
        grid,
        width,
        widths,
        heights,
        scrolls: width > available,
        slot,
    }
}

/// Draw a table. `matched` is the rolled row; the header is row 0.
pub(super) fn draw(
    (draw, at): (&Rc<super::Draw>, usize),
    table: &Table,
    laid: &Laid,
    matched: Option<usize>,
    source: Option<(&Recorder, &BlockSource)>,
    (editor, area, spelling): (Option<&Editor>, Option<AnyElement>, bool),
    (window, cx): (&mut Window, &mut App),
) -> AnyElement {
    let c = colors();
    let count = laid.widths.len();
    if count == 0 {
        return div().into_any_element();
    }
    let area = RefCell::new(area);
    let preview = Preview::default();
    let editing = editor.zip(laid.grid.as_ref()).zip(source);
    let editing = editing.map(|((editor, grid), (recorder, _))| (editor, grid, recorder));
    let rectangular = laid.grid.as_ref().is_some_and(Grid::rectangular);
    let matched = |row: usize| matched == Some(row) && row > 0;
    // Both halves of a wide table give the open cell the same height.
    let height = |row: usize| {
        let active = editing.and_then(|(editor, grid, _)| {
            let cell = editor.active?;
            (cell.table == grid.range.start && cell.row == row).then_some(editor.input_height)
        });
        let open = active.map_or(px(0.0), |input| input + XS * 2.0 + HAIRLINE_WIDTH);
        laid.heights[row].max(open)
    };
    let mut cell = |row: usize, position: usize| -> Div {
        let content = table.cell(row, position);
        let words = SharedString::from(table.text(row, position).to_owned());
        let styled = StyledText::new(words.clone()).with_runs(cell_runs(content, row));
        let map = content
            .map(|cell| cell.words.source.clone())
            .unwrap_or_default();
        let width = laid.widths[position];
        if let Some((editor, grid, recorder)) = editing
            && let Some(bytes) = grid.words(grid.cell(row, position))
        {
            let cell = grid.cell(row, position);
            let id = menu_id(editor.owner, cell);
            let popup = menu::is_open(&id, window, cx).then(|| {
                let layer = menu::LayerMenu::new(id.clone());
                cell_menu(layer, cell, editor, rectangular, grid.columns(), false)
            });
            let ruled = position > 0 && !(position == 1 && laid.scrolls);
            let rule = div().absolute().top_0().bottom_0().left(-TABLE_GAP / 2.0);
            let root = flex_row()
                .relative()
                .group(CELL_GROUP)
                .w(width)
                .flex_none()
                .min_h(height(row) - HAIRLINE_WIDTH)
                .my(-XS)
                .items_center()
                .ty(role(row))
                .text_color(c.text)
                .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    menu::open_popup(id.clone(), window, cx);
                })
                .when(ruled, |root| {
                    root.child(rule.w(HAIRLINE_WIDTH).bg(c.hairline))
                });
            let body = div().flex_1().min_w_0().mx(XS).overflow_hidden();
            let open = area.borrow_mut().take_if(|_| editor.active == Some(cell));
            let root = if let Some(open) = open {
                let ring = div().absolute().inset_0().rounded(RADIUS_CONTROL);
                root.child(ring.border(FOCUS_WIDTH).border_color(c.focus))
                    .child(body.child(open))
                    .when(laid.scrolls && position > 0 && editor.reveal, |root| {
                        root.child(kit::reveal::reveal(kit::reveal::Align::Least))
                    })
            } else {
                let layout = styled.layout().clone();
                let shown = body.child(styled);
                #[cfg(test)]
                let shown = kit::shown_text(shown, &words);
                let recorder = recorder.clone();
                let line = source.and_then(|(_, block)| block.rows.get(row).copied());
                root.child(shown)
                    .child(kit::on_prepaint(move |bounds, window, _| {
                        let Some(line) = line else { return };
                        recorder.editable(Editable {
                            line,
                            visible: bounds.intersect(&window.content_mask().bounds),
                            bounds,
                            start: bytes.start,
                            cell,
                            layout: layout.clone(),
                            words: words.clone(),
                            map: map.clone(),
                        });
                    }))
            };
            let insert = |how| plus(&preview, editor, recorder, cell, how, None);
            return root
                .when(position == 0, |root| root.child(insert(Insert::Below)))
                .when(row == 0 && rectangular, |root| {
                    root.child(insert(Insert::Right))
                })
                .children(popup.map(|popup| div().absolute().bottom_0().w_full().child(popup)));
        }
        let index = row * table.columns + position;
        let skip = spelling.then(|| map.skip_spelling.clone());
        let label = select::cell(words.clone(), styled, at, index, skip);
        let shown = match content.filter(|cell| !cell.links.is_empty()) {
            Some(cell) => {
                let label = words::Words::new(draw.part(format!("words-{at}-{index}")), label);
                let label = draw.linked_words(at, &cell.links, &words, label, window, cx);
                div().relative().child(label)
            }
            None => div().child(label),
        };
        #[cfg(test)]
        let shown = kit::shown_text(shown, &words);
        let root = div().w(width).flex_none().ty(role(row)).text_color(c.text);
        if position > 0 || laid.slot == px(0.0) {
            return root.child(shown);
        }
        let dice = matched(row).then(|| kit::icon(icons::DICE, Type::Stat, c.text));
        root.flex()
            .flex_row()
            .child(div().w(laid.slot).flex_none().children(dice))
            .child(shown.flex_1().min_w_0())
    };
    let mut row = |row: usize, positions: Range<usize>| -> Div {
        let record = source.and_then(|(recorder, block)| {
            let start = *block.rows.get(row)?;
            let end = block.rows.get(row + 1).copied().unwrap_or(block.range.end);
            let (recorder, range) = (recorder.clone(), block.range.clone());
            Some(kit::on_prepaint(move |bounds, window, _| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                recorder.row(bounds, range.clone(), start..end, Look::Table(visible));
            }))
        });
        let cells = positions.map(|position| {
            let reveal =
                laid.scrolls && position > 0 && draw.reveal_cell == Some((at, row, position));
            let reveal = reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least));
            let found = source.map(|(recorder, _)| {
                let recorder = recorder.clone();
                kit::on_prepaint(move |bounds, window, _| {
                    let visible = bounds.intersect(&window.content_mask().bounds);
                    if !visible.is_empty() {
                        recorder.cell(visible, row, position);
                    }
                })
            });
            let cell = cell(row, position)
                .relative()
                .children(found)
                .children(reveal);
            #[cfg(test)]
            let cell = cell.id(format!("table-cell-{row}-{position}"));
            cell
        });
        let line = flex_row()
            .relative()
            .gap(TABLE_GAP)
            .children(cells)
            .children(record);
        // The open cell can grow in the frame it is typed in.
        let line = match editing.is_some() && !laid.scrolls {
            true => line.min_h(height(row)),
            false => line.h(height(row)),
        };
        line.py(XS)
            .border_b(HAIRLINE_WIDTH)
            .border_color(c.hairline)
            .when(matched(row), |line| line.bg(c.selected))
    };
    let rows = 0..table.rows.len();
    // The scroll bar has its own room below the last row.
    let bar = if laid.scrolls {
        SCROLL_BAR_WIDTH + XS
    } else {
        px(0.0)
    };
    let body = if laid.scrolls {
        let room = bar
            + if editing.is_some() {
                MIN_TARGET
            } else {
                px(0.0)
            };
        let mut half = |columns: Range<usize>| {
            let header = row(0, columns.clone()).into_any_element();
            let rows = rows.clone().skip(1).map(|at| row(at, columns.clone()));
            let rows = v_flex()
                .children(rows.collect::<Vec<_>>())
                .into_any_element();
            v_flex().pb(room).child(Pinned { header, rows })
        };
        let first = half(0..1)
            .flex_none()
            .border_r(HAIRLINE_WIDTH)
            .border_color(c.hairline);
        let rest = kit::scroll::sideways(draw.part(format!("table-{at}")), half(1..count));
        flex_row()
            .w_full()
            .child(first)
            .child(div().flex_1().min_w_0().pl(TABLE_GAP).child(rest))
    } else {
        v_flex().children(rows.map(|at| row(at, 0..count)))
    };
    let body = match editing {
        None => body,
        Some((editor, grid, recorder)) => {
            let strip = |row, column, how| {
                plus(
                    &preview,
                    editor,
                    recorder,
                    grid.cell(row, column),
                    how,
                    Some(bar),
                )
            };
            let right = rectangular.then(|| strip(0, count - 1, Insert::Right));
            let preview = preview.clone();
            let edge = kit::on_paint(move |bounds: Bounds<Pixels>, window, _| {
                let Some((down, at)) = preview.get() else {
                    return;
                };
                let mut line = bounds;
                line.size.width -= MIN_TARGET;
                line.size.height -= MIN_TARGET + bar;
                if down {
                    line.origin.y = at - FOCUS_WIDTH;
                    line.size.height = FOCUS_WIDTH;
                } else {
                    line.origin.x = at - FOCUS_WIDTH;
                    line.size.width = FOCUS_WIDTH;
                }
                window.paint_quad(gpui::fill(line, c.accent));
            });
            div()
                .group(TABLE_GROUP)
                .relative()
                .pr(MIN_TARGET)
                .map(|table| match laid.scrolls {
                    true => table.w_full(),
                    false => table.pb(MIN_TARGET).w(laid.width + MIN_TARGET),
                })
                .child(body)
                .child(strip(grid.rows() - 1, 0, Insert::Below))
                .children(right)
                .child(edge)
        }
    };
    let hint = || kit::target(kit::secondary_text(MORE_COLUMNS), MORE_COLUMNS);
    v_flex()
        .when(laid.scrolls, |table| table.w_full().child(hint()))
        .child(body)
        .into_any_element()
}

/// The header stays at the top of the view while its rows scroll under it.
struct Pinned {
    header: AnyElement,
    rows: AnyElement,
}

impl Element for Pinned {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ContentMask<Pixels>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let header = self.header.request_layout(window, cx);
        let rows = self.rows.request_layout(window, cx);
        let (display, flex_direction) = (Display::Flex, FlexDirection::Column);
        let style = Style {
            display,
            flex_direction,
            ..Style::default()
        };
        (window.request_layout(style, [header, rows], cx), header)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        header: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> ContentMask<Pixels> {
        let zero = px(0.0);
        let height = window.layout_bounds(*header).size.height;
        let mut mask = window.content_mask();
        let most = (bounds.size.height - height).max(zero);
        let down = (mask.bounds.top() - bounds.top()).clamp(zero, most);
        window.with_element_offset(point(zero, down), |window| self.header.prepaint(window, cx));
        let covered = bounds.top() + down + height - mask.bounds.top();
        let covered = covered.clamp(zero, mask.bounds.size.height.max(zero));
        mask.bounds.origin.y += covered;
        mask.bounds.size.height -= covered;
        window.with_content_mask(Some(mask), |window| self.rows.prepaint(window, cx));
        mask
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        mask: &mut ContentMask<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.header.paint(window, cx);
        window.with_content_mask(Some(*mask), |window| self.rows.paint(window, cx));
    }
}
