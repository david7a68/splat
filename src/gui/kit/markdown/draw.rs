//! Draws a document's rows: paragraphs, headings, quotes, lists, links, figures and embeds.
use super::page::Quote;
use super::parse::{Block, Control, Embedded, FoldMark, FoldOf, Mode, Paragraph, Words};
use super::rows::Row;
use super::source::Look;
use super::{
    DrawnTask, Hole, Markdown, Prepared, TaskAct, fold_name, placed, section_fold_name, select,
};
use super::{FOCUSED, child, parse, rows, source, table, viewer};
use super::{follow, task_name, words};
use crate::gui::icons;
use crate::gui::kit::WithTooltip as _;
use crate::gui::kit::focus::{self, Ring};
use crate::gui::kit::{self, flex_row, fold, link_card, measure, roll_link, v_flex, wrapping_row};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, HAIRLINE_WIDTH, L, M, MIN_TARGET, RADIUS_CONTROL, READER_MEASURE, S,
    Type, TypeExt, TypeFace, XL, XS, XXL, colors,
};
use crate::markdown_view::LinkTarget;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ContentMask, Div, ElementId, Entity, FocusHandle,
    FontStyle, FontWeight, Hitbox, HitboxBehavior, Hsla, IntoElement, ObjectFit, PaintQuad,
    ParentElement, Pixels, Point, SharedString, StrikethroughStyle, Styled, StyledImage,
    StyledText, TextLayout, TextRun, UnderlineStyle, Window, div, fill, point, prelude::*, px,
    size,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher, Hash};
use std::ops::Range;
use std::rc::Rc;

pub(super) struct Draw {
    pub doc: Markdown,
    pub kept: Entity<Prepared>,
    /// A press held on a control while the words change does not act.
    pub version: u64,
    pub blocks: Rc<Vec<Block>>,
    pub rows: Rc<Vec<Row>>,
    pub source: Rc<Vec<Option<source::BlockSource>>>,
    pub presses: Option<Rc<source::Presses>>,
    pub reveal_cell: Option<(usize, usize, usize)>,
    pub spacing: Pixels,
    pub prose_measure: Option<Pixels>,
    pub table_width: Option<Pixels>,
    pub reader: crate::state_context::Key,
    pub grounds: Grounds,
}

/// What stands behind the words of a document. `PlacedRows` paints every ground before the marks of Find
/// and of the selection, so a ground never covers a mark. A row gives its ground here, not with `bg`.
#[derive(Clone, Default)]
pub(super) struct Grounds(Rc<RefCell<Vec<Ground>>>);

/// With the number of a roll, it shows only while the pointer is on one of the lines of the roll.
type Ground = (ContentMask<Pixels>, PaintQuad, Option<(usize, Hitbox)>);

impl Grounds {
    pub fn add(&self, quad: PaintQuad, window: &Window) {
        self.0
            .borrow_mut()
            .push((window.content_mask(), quad, None));
    }

    /// The ground of one line of a roll under the pointer, or with the keyboard on it (`ring`).
    fn roll(&self, control: usize, ring: bool) -> impl IntoElement + use<> {
        let grounds = self.clone();
        kit::on_prepaint(move |bounds, window, _| {
            let quad = fill(bounds, colors().raised_hover).corner_radii(RADIUS_CONTROL);
            let line = (!ring).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
            let under = line.map(|line| (control, line));
            grounds
                .0
                .borrow_mut()
                .push((window.content_mask(), quad, under));
        })
    }

    /// The ground of the box that has this child.
    pub fn under(&self, color: Hsla, radius: Pixels) -> impl IntoElement + use<> {
        let grounds = self.clone();
        kit::on_prepaint(move |bounds, window, _| {
            grounds.add(fill(bounds, color).corner_radii(radius), window);
        })
    }

    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    pub fn paint(&self, window: &mut Window) {
        let grounds = self.0.take();
        let lines = grounds.iter().filter_map(|(_, _, line)| line.as_ref());
        let under = lines.filter(|(_, line)| line.is_hovered(window));
        let under = under.map(|(roll, _)| *roll).next();
        for (mask, quad, line) in grounds {
            if line.is_some_and(|(roll, _)| Some(roll) != under) {
                continue;
            }
            window.with_content_mask(Some(mask), |window| window.paint_quad(quad));
        }
    }
}

pub(in crate::gui::kit) fn hash(value: impl Hash) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(value)
}

/// The pointer did not move far enough for a drag.
pub(super) fn still(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    (to - from).magnitude() <= gpui::DRAG_THRESHOLD
}

pub fn pressed(
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |event, window, cx| {
        let dragged = matches!(event, ClickEvent::Mouse(click)
            if !still(click.down.position, click.up.position));
        if !dragged {
            act(window, cx);
        }
    }
}

/// The dots under a roll, or under a link to a note that is not there. They take no room.
pub fn dots(words: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    // The line of a table is low: the dots would touch the feet of its digits.
    let foot = match words.size.height < MIN_TARGET {
        true => XS / 2.,
        false => XS,
    };
    let (dot, y) = (px(2.), words.bottom() - foot);
    let mut x = words.left();
    while x < words.right() {
        let bounds = Bounds::new(point(x, y), size(dot, px(1.5)));
        window.paint_quad(fill(bounds, color));
        x += dot * 2.;
    }
}

/// The same under each of these `parts` of a drawn text.
pub(super) fn dotted(text: &TextLayout, parts: &select::Dots, window: &mut Window) {
    if parts.is_empty() {
        return;
    }
    let lines = words::Line::of(text);
    for (range, color) in parts {
        for part in words::Line::parts(&lines, range) {
            dots(part, *color, window);
        }
    }
}

fn inset(quote: Quote) -> Pixels {
    match quote.icon() {
        Some(_) => XXL,
        None => L,
    }
}

pub(super) fn runs(looks: &[(Range<usize>, parse::Look)]) -> Vec<TextRun> {
    let run = |(range, look): &(Range<usize>, parse::Look)| {
        let (family, weight) = match look.icon {
            true => (icons::FAMILY, FontWeight::NORMAL),
            false => (look.role.family_name(), look.role.weight()),
        };
        let style = match look.slant {
            true => FontStyle::Italic,
            false => look.role.style(),
        };
        TextRun {
            len: range.len(),
            font: crate::gui::theme::font(family, weight, style),
            color: look.color,
            background_color: None,
            underline: look.underline.map(|color| UnderlineStyle {
                thickness: HAIRLINE_WIDTH,
                color: Some(color),
                wavy: false,
            }),
            strikethrough: look.struck.then_some(StrikethroughStyle {
                thickness: px(1.0),
                color: Some(look.color),
            }),
        }
    };
    looks.iter().map(run).collect()
}

impl Draw {
    /// The box of a code block.
    fn code_box(&self, body: Div) -> Div {
        let ground = self.grounds.under(colors().well, RADIUS_CONTROL);
        body.relative().px(S).child(ground)
    }

    fn link_stops(&self) -> bool {
        self.doc.in_row || self.doc.column.is_some()
    }

    pub fn part(&self, name: impl Into<SharedString>) -> ElementId {
        child(&self.doc.id, name)
    }

    pub fn recorder(&self, at: usize) -> Option<source::Recorder> {
        Some(source::Recorder {
            presses: self.presses.clone()?,
            block: at,
        })
    }

    /// The handle of the control at this byte, until its own words (`same`) change. The next frame
    /// builds the rows beside it.
    pub fn focus(
        &self,
        kind: &'static str,
        control: Control,
        same: impl Hash,
        window: &Window,
        cx: &mut App,
    ) -> FocusHandle {
        let same = hash(same);
        self.kept.update(cx, |kept, cx| {
            let new = || (same, cx.focus_handle().tab_stop(!self.doc.still));
            let slot = kept.focus.entry((control, kind)).or_insert_with(new);
            if slot.0 != same {
                *slot = new();
            }
            let focus = slot.1.clone();
            if focus.is_focused(window) {
                kept.focused = Some(control);
            }
            focus
        })
    }

    pub fn stops(&self, row: &Row) -> bool {
        let doc = &self.doc;
        let repair = doc.on_missing_link.is_some();
        let shown = |link: &parse::Link| repair || !matches!(link.target, LinkTarget::Missing(_));
        let linked = |links: &[parse::Link]| self.link_stops() && links.iter().any(shown);
        let stops = |block: &Block| match block {
            Block::Paragraph(p) => {
                let task = doc.on_task_press.is_some() && p.task_source.is_some();
                task || p.fold.is_some() || linked(&p.links)
            }
            Block::Figures(..) => doc.column.is_some(),
            Block::Table(table) => {
                matches!(table.rolls, Some(Ok(_)))
                    || table.rows.iter().flatten().any(|cell| linked(&cell.links))
            }
            Block::Embed(embed) => embed.interactive(),
            _ => false,
        };
        self.blocks[row.blocks.clone()].iter().any(stops)
    }

    /// The width that a table or a picture can take. In a quote it ends with the words.
    fn room(&self, at: usize) -> Option<Pixels> {
        let (width, row) = (self.table_width?, rows::row_of(&self.rows, at));
        let quotes = &self.rows[row].quotes;
        let measure = self.prose_measure.filter(|_| !quotes.is_empty());
        let insets = quotes.iter().map(|quote| inset(*quote));
        Some(
            insets.fold(width.min(measure.unwrap_or(width)), |width, inset| {
                width - inset
            }),
        )
    }

    /// A row in its quotes, which end with the words. The icon of a callout hangs beside the title.
    fn quoted(&self, inner: AnyElement, row: &Row) -> AnyElement {
        if row.quotes.is_empty() {
            return inner;
        }
        let mut titled = row.titled;
        let mut within = row.quotes.len();
        // In the editor each line keeps its place, so the band reaches into the lines beside it.
        let reach = match self.doc.view.is_reader() {
            true => [Pixels::ZERO; 2],
            false => row.ends.map(|end| if end { XS } else { Pixels::ZERO }),
        };
        let quoted = row.quotes.iter().rev().fold(inner, |inner, quote| {
            let (color, ground) = quote.colors();
            within -= 1;
            let reach = if within == 0 {
                reach
            } else {
                Default::default()
            };
            let icon = quote.icon().filter(|_| std::mem::take(&mut titled));
            // The words of the last row have the same space under them.
            let over = match icon.is_some() && self.doc.view.is_reader() {
                true => self.spacing,
                false => Pixels::ZERO,
            };
            v_flex()
                .relative()
                .border_l(px(2.0))
                .border_color(color)
                .children(ground.map(|ground| self.band(ground, color, reach)))
                .pl(inset(*quote) - px(2.0))
                .pt(over)
                .when_some(icon, |row, icon| {
                    let icon = div().icon_font(Type::Body).text_color(color).child(icon);
                    let line = flex_row().items_center().h(self.doc.size.line(Type::Prose));
                    row.child(line.absolute().top(over).left(S - px(2.0)).child(icon))
                })
                .child(inner)
                .into_any_element()
        });
        self.measured(v_flex()).child(quoted).into_any_element()
    }

    /// The ground of a callout and its bar.
    fn band(
        &self,
        ground: Hsla,
        bar: Hsla,
        [over, under]: [Pixels; 2],
    ) -> impl IntoElement + use<> {
        let grounds = self.grounds.clone();
        kit::on_prepaint(move |mut bounds, window, _| {
            bounds.origin.y -= over;
            bounds.size.height += over + under;
            grounds.add(fill(bounds, ground), window);
            bounds.origin.x -= px(2.0);
            bounds.size.width = px(2.0);
            grounds.add(fill(bounds, bar), window);
        })
    }

    fn measured(&self, element: Div) -> Div {
        element.when_some(self.prose_measure, Div::max_w)
    }

    pub fn row(
        self: &Rc<Self>,
        row: &Row,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let blocks = row.blocks.clone();
        let blocks = blocks.filter_map(|at| self.block(at, window, cx));
        let elements: Vec<AnyElement> = blocks.collect();
        if elements.is_empty() {
            return None;
        }
        let inner = v_flex().children(elements).into_any_element();
        Some(self.quoted(inner, row))
    }

    /// The mark of a table that shows its roll controls takes no room of its own.
    fn roll_mark(&self, at: usize) -> bool {
        let mark = |at: usize| matches!(self.blocks.get(at), Some(Block::Managed(name)) if name == "Splat rolls");
        let at = if mark(at) { at } else { at.wrapping_sub(1) };
        self.doc.on_table.is_some()
            && mark(at)
            && matches!(self.blocks.get(at + 1), Some(Block::Blank(_)))
            && matches!(self.blocks.get(at + 2), Some(Block::Table(_)))
    }

    /// Only the ends of quotes come after this block.
    fn ends(&self, at: usize) -> bool {
        let mut rest = self.blocks[at + 1..].iter();
        let flush = self.doc.ends_flush;
        rest.all(|block| flush && matches!(block, Block::QuoteEnd | Block::Gap(_)))
    }

    fn block(self: &Rc<Self>, at: usize, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let block = &self.blocks[at];
        let source = self.source[at].as_ref();
        let lines = source.map_or(1, |source| source.lines.len().max(1));
        let written = !self.doc.view.is_reader();
        let line = self.doc.size.line(Type::Prose);
        let muted = |words: String| div().w_full().h(line).child(kit::secondary_text(words));
        Some(match block {
            Block::Gap(_) if self.doc.ends_flush && self.ends(at) => {
                kit::gap(px(0.)).into_any_element()
            }
            Block::Gap(gap) => kit::gap(*gap).into_any_element(),
            Block::Blank(_) | Block::Managed(_) if self.roll_mark(at) => return None,
            Block::Blank(height) => self.source_block(at, div().w_full().h(*height)),
            Block::Hidden { comment: false } => {
                self.source_block(at, div().w_full().h(line * lines as f32))
            }
            Block::Hidden { comment: true } => {
                self.source_block(at, muted(parse::COMMENT_MARK.to_owned()))
            }
            Block::Managed(name) => {
                self.source_block(at, muted(format!("{} {name}", parse::COMMENT_MARK)))
            }
            Block::Rule { .. } if written => {
                let row = flex_row().items_center().w_full().h(line);
                self.source_block(at, self.measured(row).child(kit::rule()))
            }
            Block::Rule { heading } => {
                let tile = self.doc.mode == Mode::Tile && !heading;
                let row = self.measured(div().w_full());
                let row = row.pb(if tile { S } else { self.spacing });
                let rule = self.source_block(at, kit::rule());
                row.child(rule).into_any_element()
            }
            // A comment on many lines draws as one.
            Block::Paragraph(p) if lines > 1 && p.words.text.trim() == parse::COMMENT_MARK => {
                self.source_block(at, muted(parse::COMMENT_MARK.to_owned()))
            }
            Block::Paragraph(p) => {
                let flush = self.doc.mode == Mode::Dense || self.doc.ends_flush;
                let spaced = !written && !(flush && self.ends(at));
                self.measured(v_flex())
                    .child(match p.code_block {
                        true => self
                            .code_box(
                                div()
                                    .w_full()
                                    .flex_grow(1.0)
                                    .when(!written, |body| body.py(S)),
                            )
                            .child(self.paragraph(at, p, window, cx))
                            .into_any_element(),
                        false => self.paragraph(at, p, window, cx),
                    })
                    .when(spaced, |body| body.pb(self.spacing + p.after))
                    .when(written, |body| {
                        let words = p.words.line * lines as f32;
                        let body = body.min_h(p.before + words + p.after);
                        body.pt(p.before).pb(p.after)
                    })
                    .into_any_element()
            }
            Block::Section { title, first } => {
                let heading = match self.doc.mode == Mode::Tile {
                    true => super::TileProse::heading(title, *first, self.doc.size),
                    false => kit::ruled_heading(title.clone(), *first),
                };
                let row = self.measured(div().w_full().relative());
                self.source_block(at, row.child(select::labels(at)).child(heading))
            }
            Block::Figures(figures, caption) => {
                self.source_block(at, self.figures(at, figures, caption, window, cx))
            }
            Block::Table(table) => match self.room(at) {
                Some(width) => {
                    let laid = self.laid_table(at, table, width, window, cx);
                    self.table(at, table, &laid, None, window, cx)
                }
                None => div().h(Type::Stat.line_px()).into_any_element(),
            },
            Block::Fields(rows) => self.source_block(at, self.fields(at, rows)),
            Block::Embed(embed) => {
                let element = self.embed(embed, cx);
                let presses = self.presses.clone();
                let outside = presses.filter(|_| written && embed.interactive());
                self.measured(div().w_full().relative())
                    .when_some(outside, |row, presses| {
                        row.child(kit::on_prepaint(move |bounds, _, _| presses.ignore(bounds)))
                    })
                    .pb(self.spacing)
                    .child(self.source_block(at, element))
                    .into_any_element()
            }
            Block::QuoteStart(_) | Block::QuoteEnd | Block::Heading(_) | Block::Anchor(_) => {
                return None;
            }
        })
    }

    fn source_block(&self, at: usize, element: impl IntoElement) -> AnyElement {
        let element = element.into_any_element();
        let Some((presses, block)) = self.recorder(at).zip(self.source[at].as_ref()) else {
            return element;
        };
        let range = block.range.clone();
        let (lines, look) = match &self.blocks[at] {
            Block::Blank(_) | Block::Hidden { comment: false } => {
                (block.lines.clone(), Look::Blank)
            }
            Block::Rule { .. } => (block.lines.clone(), Look::Whole),
            Block::Fields(_) => (Vec::new(), Look::Whole),
            _ => (vec![block.range.start], Look::Whole),
        };
        div()
            .child(element)
            .on_children_prepainted(move |bounds, _, _| {
                presses.lines(bounds[0], range.clone(), &lines, look);
            })
            .into_any_element()
    }

    fn task_box(
        &self,
        paragraph: &Paragraph,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement> {
        self.doc.on_task_press.as_ref()?;
        let (kept, words) = (self.kept.clone(), self.doc.source.clone());
        let (byte, done) = (paragraph.task_source?, paragraph.task?);
        let focus = self.focus("task", byte, &paragraph.words.text, window, cx);
        let name = SharedString::from(task_name(done, &paragraph.words.text));
        let control = div()
            .id(self.part(format!("task-{byte}-{}", self.version)))
            .when_some(self.doc.task_hint, |task, hint| {
                let keyboard = link_card::keyboard_on(&focus, window);
                kit::button::with_hint(task, hint.into(), keyboard)
            })
            .absolute()
            .right_0()
            .top((paragraph.words.line - MIN_TARGET) / 2.0)
            .size(MIN_TARGET)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .role(gpui::Role::CheckBox)
            .aria_label(name.clone())
            .aria_toggled(gpui::accesskit::Toggled::from(done))
            .when_some(self.doc.on_task_visible.clone(), |control, visible| {
                control.child(kit::on_paint(move |bounds, window, _| {
                    if kit::fully_visible(bounds, window) {
                        visible(byte);
                    }
                }))
            })
            .on_click(pressed(move |window, cx| {
                let act = TaskAct { at: byte, done };
                kept.update(cx, |kept, _| kept.ticked = Some((words.clone(), act)));
                window.refresh();
            }));
        let control = source::control(control, self.presses.as_ref());
        let control = focus::tab_stop(control, &focus, Ring::Border, window, cx);
        Some(kit::target_as(control, name, Some(gpui::Role::CheckBox)))
    }

    fn embed(self: &Rc<Self>, embed: &parse::Embed, cx: &mut App) -> AnyElement {
        let host = match &self.doc.view {
            super::View::Formatted(visual) => (visual.on_embed.clone(), visual.edit_embed.clone()),
            _ => (None, None),
        };
        let edit = embed.edit.clone().zip(host.1).map(|(range, edit)| {
            kit::Button::quiet(
                self.part(format!("edit-embed-{}", embed.control)),
                "Edit link",
            )
            .density(Density::Read)
            .name(format!("Edit link to {}", &self.doc.source[range.clone()]))
            .on_click(move |_, window, cx| edit(range.clone(), window, cx))
        });
        let (file, caption) = match &embed.shown {
            Embedded::Fault(words) => {
                return kit::Message::new(kit::Tone::Warning, words.clone())
                    .small()
                    .when_some(edit, |message, edit| message.action(edit))
                    .into_any_element();
            }
            Embedded::Note { file, caption, .. } => (file.clone(), caption.clone()),
        };
        // The link opens the note it showed, even when another note takes its name.
        let to = super::link_index_of(cx).and_then(|index| index.destination_of(file.id()));
        let target = LinkTarget::Note(file.id().to_string());
        let (draw, opens) = (self.clone(), to.clone());
        let from = self.part(format!("from-{}", embed.control));
        let given = self.doc.given.clone();
        let reader = self.doc.embed_reader(&self.kept, embed, given, cx);
        let link = kit::Link::object(from, caption, to)
            .keeps_ctrl(self.doc.keeps_ctrl)
            .small()
            .wrap()
            .on_click(move |_, window, cx| match &host.0 {
                Some(action) => action(&file, window, cx),
                None => follow::follow(&draw.doc, &target, opens.as_ref(), window, cx),
            });
        let muted = |words| kit::text(Type::Small, colors().muted, words).flex_none();
        let from = kit::h_flex().min_w_0().gap(S);
        let from = from.child(muted("From")).child(link);
        let state = kit::h_flex().gap(XS).child(muted("Read only"));
        let body = v_flex()
            .relative()
            .border_l(HAIRLINE_WIDTH)
            .border_color(colors().rule)
            .pl(S)
            .gap(XS);
        let Some(reader) = reader else {
            return body.into_any_element();
        };
        body.child(select::entry(reader.id.clone(), reader.file.clone()))
            .child(
                wrapping_row()
                    .gap_x(M)
                    .child(from)
                    .child(state.children(edit)),
            )
            .child(reader)
            .child(select::end())
            .into_any_element()
    }

    /// The fold arrow stands after the title of a section and before the title of a callout. The
    /// arrow of an open section shows under the pointer, with the keyboard and while the DM
    /// writes the heading (`writing`).
    fn folding(
        &self,
        (p, mark): (&Paragraph, &FoldMark),
        words: AnyElement,
        writing: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let c = colors();
        let (title, line) = (p.words.text.as_str(), p.words.line);
        let folds = self.doc.heading_folds.as_ref();
        let (heading, name, open) = match mark.key {
            FoldOf::Heading(line) => {
                let hidden = |folds: &super::HeadingFolds| {
                    let found = folds.hidden.binary_search_by_key(&line, |fold| fold.0);
                    found.is_ok()
                };
                (true, section_fold_name(title), !folds.is_some_and(hidden))
            }
            FoldOf::Callout(_) => (false, fold_name(title), mark.open),
        };
        let focus = self.focus("fold", mark.control, &name, window, cx);
        let (kept, key) = (self.kept.clone(), mark.key);
        let above = ((line - MIN_TARGET) / 2.0).max(px(0.0));
        let on_heading = folds.map(|folds| folds.on_press.clone());
        let finding = self.doc.find_words().is_some();
        let control = div()
            .id(self.part(format!("fold-{}-{}", mark.control, self.version)))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(MIN_TARGET)
            .when(!heading, |control| control.mt(above))
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .text_color(c.muted)
            .hover(|style| style.text_color(c.text))
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(name.clone()))
            .child(div().icon_font(Type::Small).child(fold::caret(open)))
            .on_click(pressed(move |window, cx| {
                match key {
                    FoldOf::Callout(key) => {
                        kept.update(cx, |kept, _| kept.pressed.insert(key, (!open, finding)));
                    }
                    FoldOf::Heading(line) => {
                        if let Some(on_heading) = &on_heading {
                            on_heading(line, open, window, cx);
                        }
                    }
                }
                window.refresh();
            }));
        let control = source::control(control, self.presses.as_ref());
        let control = focus::tab_stop(control, &focus, Ring::Border, window, cx);
        let mut control = kit::expanded(control, &name, open);
        let focused = focus.is_focused(window);
        if focused {
            control = kit::target(control, format!("{FOCUSED}{name}"));
        }
        let control = kit::target_as(control, name, Some(gpui::Role::Button));
        if heading {
            const TITLE: &str = "fold-title";
            let end = measure::runs_width(window, p.size, title, &runs(&p.words.looks));
            let room = self.prose_measure.into_iter().chain(self.table_width);
            let end = room.fold(end, |end, room| end.min(room - MIN_TARGET));
            let place = div().absolute().left(end).top((line - MIN_TARGET) / 2.0);
            let control = control.when(open && !focused && !writing, |control| {
                // Tab still finds it.
                control
                    .opacity(0.0)
                    .group_hover(TITLE, |style| style.opacity(1.0))
            });
            return div()
                .group(TITLE)
                .relative()
                .w_full()
                .pr(MIN_TARGET)
                .child(words)
                .child(place.child(control))
                .into_any_element();
        }
        flex_row()
            .items_start()
            .child(control)
            .child(div().flex_1().min_w_0().child(words))
            .into_any_element()
    }

    fn paragraph(
        self: &Rc<Self>,
        at: usize,
        paragraph: &Paragraph,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let words = self.words(at, paragraph, window, cx);
        let words = match &paragraph.fold {
            Some(fold) => self.folding((paragraph, fold), words, false, window, cx),
            None => words,
        };
        if paragraph.lead.is_none() && paragraph.depth == 0 {
            return words;
        }
        self.marked(at, paragraph, true, words, window, cx)
    }

    fn marked(
        &self,
        at: usize,
        paragraph: &Paragraph,
        recorded: bool,
        words: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let recorder = self.recorder(at).filter(|_| recorded);
        let stop = paragraph.words_at.is_none();
        let mark = paragraph.lead.as_ref().map(|lead| {
            let line = lead.line;
            let record = recorder
                .zip(self.source[at].as_ref())
                .map(|(presses, block)| {
                    let range = block.range.clone();
                    kit::on_prepaint(move |bounds, _, _| {
                        let size = gpui::size(bounds.size.width, line);
                        presses.mark(Bounds::new(bounds.origin, size), range.clone(), stop);
                    })
                });
            div()
                .flex_none()
                .whitespace_nowrap()
                .relative()
                .text_size(paragraph.size)
                .line_height(line)
                .child(StyledText::new(lead.text.clone()).with_runs(runs(&lead.looks)))
                .children(record)
                .children(self.task_box(paragraph, window, cx))
        });
        let room = XL * paragraph.depth as f32;
        let lead = flex_row().flex_none().min_w(room).justify_end();
        let row = flex_row().child(lead.children(mark));
        let body = div().flex_1().min_w_0();
        let Some(end) = self.task_end(at, paragraph, window, cx) else {
            return row.child(body.child(words)).into_any_element();
        };
        // Reserve the same writing width before and after the tick. The control
        // follows the words without changing the width or wrapping of the input.
        let text = &paragraph.words;
        let width = self.task_width(paragraph, recorded, window);
        let line = div()
            .mr(S + end.width)
            .when_some(width.filter(|_| recorded), Div::max_w);
        let action = end.control.map(|control| {
            let space = div().flex_1().min_w_0().when_some(width, Div::max_w);
            let button = flex_row()
                .flex_none()
                .items_center()
                .h(text.line)
                .occlude()
                .child(control);
            flex_row()
                .absolute()
                .top_0()
                .w_full()
                .gap(S)
                .child(space)
                .child(source::control(button, self.presses.as_ref()))
        });
        row.child(body.relative().child(line.child(words)).children(action))
            .into_any_element()
    }

    /// The editor shows the same styled words, plus any spaces the DM just
    /// typed. Stay at the edge while composing or showing different source.
    fn task_width(&self, paragraph: &Paragraph, recorded: bool, window: &Window) -> Option<Pixels> {
        let text = &paragraph.words;
        let size = paragraph.size;
        let mut width = measure::runs_width(window, size, &text.text, &runs(&text.looks));
        if !recorded {
            let super::View::Formatted(visual) = &self.doc.view else {
                return None;
            };
            let input = visual.task_input.as_deref()?;
            let extra = input.strip_prefix(text.text.as_str())?;
            if !extra.trim_matches(' ').is_empty() {
                return None;
            }
            width += measure::shaped(window, Type::Prose.font(), size, extra);
        }
        // A one-letter link still takes a whole target.
        Some(width.ceil().max(MIN_TARGET))
    }

    fn task_end(
        &self,
        at: usize,
        paragraph: &Paragraph,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<super::AtEnd> {
        let super::View::Formatted(visual) = &self.doc.view else {
            return None;
        };
        let (end, done) = visual.task_end.as_ref().zip(paragraph.task)?;
        let start = self.source[at].as_ref()?.range.start;
        let words = &paragraph.words.written();
        let leads = |link: &parse::Link| {
            let to = follow::destination(&self.doc, &link.target, cx)?;
            Some((link.range.clone(), to))
        };
        let links = paragraph.links.iter().filter_map(leads).collect();
        let task = DrawnTask {
            start,
            done,
            words,
            links,
            focus: self.focus("task-end", start, words, window, cx),
        };
        end(&task, window, cx)
    }

    fn words(
        self: &Rc<Self>,
        at: usize,
        paragraph: &Paragraph,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Words {
            text,
            looks,
            source: map,
            line,
        } = &paragraph.words;
        let recording = self.recorder(at).zip(self.source[at].as_ref());
        let block = div()
            .relative()
            .w_full()
            .text_size(paragraph.size)
            .line_height(*line)
            .when(self.presses.is_some(), |block| block.cursor_text());
        if text.is_empty()
            && let Some(start) = paragraph.words_at
            && let Some((recorder, source)) = &recording
        {
            // An empty item takes a press and a caret on its whole line.
            let (recorder, range) = (recorder.clone(), source.range.clone());
            let record = kit::on_prepaint(move |bounds, _, _| {
                recorder.row(bounds, range.clone(), start..range.end, Look::Blank);
            });
            return block.h(*line).child(record).into_any_element();
        }
        let shown = SharedString::from(text.clone());
        let styled = StyledText::new(shown.clone()).with_runs(runs(looks));
        let mut part = select::Label::new(shown.clone(), styled, Some((at, 0)));
        part.fills = self.fills(looks);
        part.dots = paragraph.words.dots();
        if let Some((recorder, source)) = recording {
            part.source = Some((recorder, source.range.clone(), map.clone()));
        }
        #[cfg(feature = "test-support")]
        let block = kit::shown_text(block, text);
        if paragraph.links.is_empty() {
            return block.child(part).into_any_element();
        }
        let part = self.linked_words(&paragraph.links, &shown, part, false, window, cx);
        kit::target(block.child(part), shown).into_any_element()
    }

    pub fn fills(&self, looks: &[(Range<usize>, parse::Look)]) -> select::Fills {
        let mut fills: Vec<(Range<usize>, Hsla)> = Vec::new();
        for (range, look) in looks {
            let Some(color) = look.fill else { continue };
            // One ground for words that touch: each ground reaches past its words.
            match fills.last_mut() {
                Some((last, same)) if last.end == range.start && *same == color => {
                    last.end = range.end;
                }
                _ => fills.push((range.clone(), color)),
            }
        }
        (fills, self.grounds.clone())
    }

    pub fn linked_words(
        self: &Rc<Self>,
        links: &[parse::Link],
        text: &SharedString,
        mut part: select::Label,
        in_table: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> select::Label {
        let mut entry = 0;
        for link in links {
            let mut range = link.range.clone();
            let mut words = text[range.clone()].trim().to_owned();
            if matches!(link.target, LinkTarget::Missing(_)) {
                if self.doc.on_missing_link.is_none() {
                    continue;
                }
            } else if self.doc.entries {
                let gap = &text[entry..range.start];
                let blank = |c: char| c.is_whitespace() && c != '\u{a0}';
                range.start = entry + gap.rfind(blank).map_or(0, |at| at + 1);
                entry = range.end;
                words = text[range.clone()].trim().replace('\u{a0}', " ");
            }
            let place = self.link_target(link, words.into(), in_table, window, cx);
            part.links.push((range, place));
        }
        part
    }

    /// A target over each line of a link. The first takes the keyboard.
    fn link_target(
        self: &Rc<Self>,
        link: &parse::Link,
        words: SharedString,
        in_table: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> select::PlaceLink {
        let doc = &self.doc;
        let (target, control) = (link.target.clone(), link.control);
        let focus = self.focus(
            "link",
            control,
            (&*words, format!("{target:?}")),
            window,
            cx,
        );
        let ring = focus.is_focused(window) && window.last_input_was_keyboard();
        let due = self.link_stops() && focus::due(&focus, window, cx);
        let name = follow::accessible_name(doc, &words, &target);
        let to = follow::destination(doc, &target, cx);
        let link_id = self.part(format!("card-{control}"));
        let card = to.clone().map(|to| {
            let to = link_card::Subject::Link(to);
            let keyboard = link_card::keyboard_on(&focus, window);
            let shown = link_card::prepare(&link_id, &to, keyboard, window, cx);
            (to, shown)
        });
        let rolls = match &target {
            LinkTarget::Roll(link) => Some(link.clone()),
            _ => None,
        };
        let answer = doc.ctx.clone().zip(rolls);
        let modes = follow::modes(doc, &target);
        let press: kit::OnAct = {
            let (draw, focus, target) = (self.clone(), focus.clone(), target.clone());
            Rc::new(move |window, cx| {
                let doc = &draw.doc;
                match (&target, &doc.on_missing_link, &doc.ctx) {
                    (LinkTarget::Missing(_), Some(repair), _) => {
                        return repair(control, window, cx);
                    }
                    (LinkTarget::Roll(link), _, Some(ctx)) if doc.on_target.is_none() => {
                        roll_link::pressed(ctx, &focus, link);
                    }
                    _ => {}
                }
                follow::follow(doc, &target, to.as_ref(), window, cx);
            })
        };
        let is_name = in_table && !matches!(target, LinkTarget::Roll(_) | LinkTarget::Missing(_));
        let draw = self.clone();
        Box::new(move |lines: Vec<Bounds<Pixels>>| {
            let presses = draw.presses.as_ref();
            let editable = presses.filter(|_| target.editable());
            let whole = lines.iter().copied().reduce(|a, b| a.union(&b));
            let shown = card.as_ref().and_then(|(_, shown)| shown.clone());
            // Only a note editor has the menu that repairs a link.
            let repairs = editable.is_some() && draw.doc.on_press_source.is_some();
            let layer = shown
                .zip(whole)
                .map(|(shown, whole)| link_card::layer(shown, Some(whole), repairs));
            let place = |(line, bounds): (usize, &Bounds<Pixels>)| {
                let height = bounds.size.height.max(MIN_TARGET);
                let id = draw.part(format!("link-{control}-{line}-{}", draw.version));
                let press = press.clone();
                let mut element = div()
                    .id(id.clone())
                    .absolute()
                    .left(bounds.left())
                    .top(bounds.top() - (height - bounds.size.height) / 2.0)
                    .w(bounds.size.width)
                    .h(height)
                    .cursor_pointer()
                    .on_click(pressed(move |window, cx| press(window, cx)));
                if draw.doc.in_row {
                    element = kit::link::in_row(element);
                }
                if let Some(presses) = editable {
                    let (presses, focus) = (presses.clone(), focus.clone());
                    element = element.child(kit::on_paint(move |bounds, _, _| {
                        presses.link(bounds, control, focus);
                    }));
                }
                if is_name {
                    let foot = (height - bounds.size.height) / 2.0;
                    let line = div().absolute().left_0().right_0().bottom(foot);
                    let line = line.h(HAIRLINE_WIDTH).bg(colors().text);
                    let line = line.when(!ring, |line| {
                        line.invisible()
                            .group_hover(id.to_string(), |line| line.visible())
                    });
                    element = element.group(id.to_string()).child(line);
                }
                if matches!(target, LinkTarget::Roll(_)) {
                    let foot = (height - bounds.size.height) / 2.0;
                    let ground = div().absolute().left_0().right_0().mx(-XS / 2.0);
                    let ground = ground.top(foot).bottom(foot);
                    // The hover style draws the reader again when the pointer comes or goes.
                    element = element
                        .hover(|style| style)
                        .child(ground.child(draw.grounds.roll(control, ring)));
                }
                if ring {
                    // Outside the words, so the ring covers no letter.
                    let ring = div().absolute().inset_0().mx(-XS / 2.0);
                    let ring = ring.rounded(RADIUS_CONTROL).border(FOCUS_WIDTH);
                    element = element.child(ring.border_color(colors().focus));
                }
                element = source::control(element, presses);
                if let Some((to, _)) = &card {
                    if let link_card::Subject::Link(destination) = to {
                        element = kit::link::middle_click(element, destination.clone());
                    }
                    element = link_card::hook(element, link_id.clone(), id, to.clone());
                } else if let Some(tip) = follow::hint(&target) {
                    element = element.with_tooltip(tip);
                }
                if line > 0 {
                    return element.into_any_element();
                }
                if let Some(ask) = &modes {
                    let inspired = |(ctx, _): &(_, _)| crate::rolls::inspired(ctx);
                    let inspired = answer.as_ref().is_some_and(inspired);
                    let focus = Some(focus.clone());
                    element =
                        roll_link::modes(element, link_id.clone(), ask.clone(), focus, inspired);
                }
                // Tab reaches a link only where it can come into view.
                if draw.link_stops() {
                    element = focus::tab_stop_due(element, &focus, Ring::None, due)
                        .key_context(kit::pane_step::TEXT_LINK);
                }
                element = element
                    .role(gpui::Role::Link)
                    .aria_label(SharedString::from(name.clone()))
                    .children(
                        answer
                            .as_ref()
                            .and_then(|(ctx, link)| roll_link::result(Some(ctx), &focus, link)),
                    );
                let element = kit::target_as(element, words.clone(), Some(gpui::Role::Link));
                if ring {
                    kit::target(element, format!("{FOCUSED}{words}")).into_any_element()
                } else {
                    element.into_any_element()
                }
            };
            lines.iter().enumerate().map(place).chain(layer).collect()
        })
    }

    fn figures(
        &self,
        at: usize,
        figures: &[parse::Figure],
        caption: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let name = match caption.trim() {
            "" => "Image".to_owned(),
            caption => caption.to_owned(),
        };
        // It takes the room of the pane, also past the measure of the words.
        const TALLEST: Pixels = px(520.0);
        let row = rows::row_of(&self.rows, at);
        let room = self.room(at).unwrap_or(READER_MEASURE);
        let mut column = v_flex().items_start().gap(S).pb(S);
        for parse::Figure { path, control } in figures {
            // A row keeps no height until its image is there.
            let image = kit::portrait::size(path, window, cx);
            if image.is_none() {
                self.kept.read(cx).heights.borrow_mut().loading(row);
            }
            let shown = image.and_then(Result::ok).map(|size| {
                size.map(|side| side * (room / size.width).min(TALLEST / size.height).min(1.0))
            });
            let focus = self.focus("figure", *control, path, window, cx);
            let (kept, opener) = (self.kept.clone(), focus.clone());
            let opened = (path.clone(), name.clone());
            let image = viewer::whole(path.clone()).max_w_full().max_h(TALLEST);
            let image = image.when_some(shown, |image, size| image.w(size.width).h(size.height));
            let figure = div()
                .id(self.part(format!("figure-{control}-{}", self.version)))
                .max_w_full()
                .min_w(MIN_TARGET)
                .min_h(MIN_TARGET)
                .rounded(RADIUS_CONTROL)
                .relative()
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(format!("{name}, open full size")))
                .on_click(pressed(move |window, cx| {
                    let (path, name) = opened.clone();
                    let open = viewer::Viewing::open(path, name, opener.clone(), window, cx);
                    kept.update(cx, |kept, _| kept.viewing = Some(open));
                    window.refresh();
                }))
                .child(image.object_fit(ObjectFit::Contain));
            let mut figure = source::control(figure, self.presses.as_ref());
            if self.doc.column.is_some() {
                figure = focus::tab_stop(figure, &focus, Ring::Border, window, cx);
            }
            column = column.child(kit::target_as(
                figure,
                name.clone(),
                Some(gpui::Role::Button),
            ));
        }
        column.into_any_element()
    }

    pub fn hole(
        self: &Rc<Self>,
        hole: Hole,
        drawn: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> placed::HoleRow {
        let Hole {
            range,
            mut element,
            nested,
        } = hole;
        let mut covered = rows::in_range(&self.rows, &range);
        // An open item starts at its words, and the row draws its mark. The other words of an item
        // have its depth too.
        let (above, first) = (covered.start.checked_sub(1), covered.clone().next());
        let item = above.into_iter().chain(first).find_map(|row| {
            let opens = |at: &usize| match &self.blocks[*at] {
                Block::Paragraph(p) if row < covered.start => p.words_at == Some(range.start),
                Block::Paragraph(p) => p.lead.is_none() && p.depth > 0,
                _ => false,
            };
            Some((row, self.rows[row].blocks.clone().find(opens)?))
        });
        if let Some((row, at)) = item
            && let Block::Paragraph(p) = &self.blocks[at]
        {
            covered = row..covered.end.max(row + 1);
            let mut p = Cow::Borrowed(p);
            if nested {
                p.to_mut().nest();
            }
            element = self.marked(at, &p, false, element, window, cx);
        }
        let row = self.rows.get(covered.start);
        let blocks = row.map_or(0..0, |row| row.blocks.clone());
        let clamp = |row: usize| row.clamp(drawn.start, drawn.end);
        let covered = clamp(covered.start)..clamp(covered.end);
        let empty = |at: usize| match &self.blocks[at] {
            Block::Blank(height) if covered.len() == 1 && !self.doc.fresh => {
                let lines = self.source[at].as_ref().map_or(1, |line| line.lines.len());
                Some((*height, self.doc.size.line(Type::Prose) * lines as f32))
            }
            _ => None,
        };
        let area = div().id(self.part("hole")).w_full();
        let area = match blocks.clone().find_map(empty) {
            // An open empty line keeps its height, and its text area can stand over the rows
            // beside it.
            Some((height, lines)) => {
                let over = div().absolute().top((height - lines) / 2.0).w_full();
                area.relative().h(height).child(over.child(element))
            }
            None => area.child(element),
        };
        let area = source::control(area, self.presses.as_ref()).into_any_element();
        let place = |element: AnyElement| placed::HoleRow {
            covered: covered.clone(),
            element: v_flex()
                .w_full()
                .child(match self.rows.get(covered.start) {
                    Some(row) => self.quoted(element, row),
                    None => element,
                })
                .into_any_element(),
        };
        // The measure is for the whole row, also for the mark before the words.
        let open = |row: Div| place(self.measured(row.w_full()).into_any_element());
        let editor = self.doc.table_editor.as_ref();
        if let Some((editor, cell)) = editor.and_then(|editor| Some((editor, editor.active?)))
            && self.table_width.is_some()
        {
            for at in blocks.clone() {
                let (Block::Table(table), Some(width)) = (&self.blocks[at], self.room(at)) else {
                    continue;
                };
                let laid = self.laid_table(at, table, width, window, cx);
                let grid = laid.grid.as_ref();
                if grid.is_some_and(|grid| grid.range.start == cell.table) {
                    let editing = Some((width, laid.clone()));
                    self.kept.update(cx, |kept, _| kept.editing = editing);
                    return place(self.table(at, table, &laid, Some(area), window, cx));
                }
            }
            // An edit can turn the table into one that has no cells to edit.
            let act = editor.act.clone();
            window.defer(cx, move |window, cx| {
                act(cell, table::Action::Fallback, window, cx)
            });
        } else {
            self.kept.update(cx, |kept, _| {
                if kept.editing.take().is_some() {
                    kept.tables.clear();
                }
            });
        }
        if covered.len() != 1 {
            return open(div().child(area));
        }
        // An open heading keeps its arrow and the space around it, and an open code block its box.
        for at in blocks {
            match &self.blocks[at] {
                Block::Paragraph(p) if p.heading.is_some() => {
                    let area = match &p.fold {
                        Some(fold) if fold.key == FoldOf::Heading(range.start) => {
                            self.folding((p, fold), area, true, window, cx)
                        }
                        _ => area,
                    };
                    return open(div().pt(p.before).pb(p.after).child(area));
                }
                Block::Paragraph(p) if p.code_block => {
                    return open(self.code_box(div()).child(area));
                }
                _ => {}
            }
        }
        open(div().child(area))
    }

    fn fields(&self, at: usize, rows: &[Vec<String>]) -> impl IntoElement {
        let text = colors().text;
        let available = self.table_width.unwrap_or(READER_MEASURE);
        let label = (available * 0.25).clamp(px(100.0), px(145.0));
        let value = (available - label - L).max(px(70.0));
        v_flex()
            .relative()
            .child(select::labels(at))
            .gap(self.spacing)
            .children(rows.iter().map(|row| {
                let [field, shown] = field_row(row);
                let field = kit::text(Type::StatLabel, text, field);
                let shown = kit::text(Type::Stat, text, shown);
                flex_row()
                    .gap(M)
                    .child(div().w(label).flex_none().child(field))
                    .child(div().w(value).min_w_0().child(shown))
            }))
    }
}

pub(super) fn field_row(row: &[String]) -> [String; 2] {
    let cell = |at: usize| row.get(at).map_or("", |cell| cell.trim());
    let value = parse::display_field_value(cell(1));
    [cell(0).replace('_', " "), value]
}
