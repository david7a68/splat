//! Draws a document's rows: paragraphs, headings, quotes, lists, links, figures and embeds.
use super::parse::{Block, Control, Embedded, FoldMark, FoldOf, Mode, Paragraph, Words};
use super::rows::Row;
use super::source::Look;
use super::{FOCUSED, SECTION_RULE_GAP, SectionLook, child, parse, rows, source, table, viewer};
use super::{Hole, Markdown, Prepared, TaskAct, fold_name, placed, section_fold_name, select};
use super::{follow, task_name, words};
use crate::gui::icons;
use crate::gui::kit::focus::{self, Ring};
use crate::gui::kit::{self, flex_row, fold, link_card, roll_link, v_flex, wrapping_row};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, HAIRLINE_WIDTH, L, M, MIN_TARGET, RADIUS_CONTROL, READER_MEASURE, S,
    Type, TypeExt, TypeFace, XL, XS, colors,
};
use crate::markdown_view::LinkTarget;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, ElementId, Entity, FocusHandle, FontStyle,
    FontWeight, IntoElement, ObjectFit, ParentElement, Pixels, Point, SharedString,
    StrikethroughStyle, Styled, StyledImage, StyledText, TextRun, UnderlineStyle, Window, div, img,
    prelude::*, px,
};
use std::ops::Range;
use std::rc::Rc;

pub(super) struct Draw {
    pub doc: Markdown,
    pub kept: Entity<Prepared>,
    pub blocks: Rc<Vec<Block>>,
    pub rows: Rc<Vec<Row>>,
    pub source: Rc<Vec<Option<source::BlockSource>>>,
    pub presses: Option<Rc<source::Presses>>,
    /// The table cell a Find reveals: its block, row and column.
    pub reveal_cell: Option<(usize, usize, usize)>,
    pub spacing: Pixels,
    pub prose_measure: Option<Pixels>,
    pub table_width: Option<Pixels>,
    pub reader: crate::roll_table::Reader,
}

/// The pointer did not move far enough for a drag.
pub(super) fn still(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let moved = to - from;
    moved.x.abs().max(moved.y.abs()) <= px(3.0)
}

/// A click that did not become a drag.
pub(super) fn pressed(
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

fn quoted(inner: AnyElement, quotes: usize) -> AnyElement {
    (0..quotes).fold(inner, |inner, _| {
        v_flex()
            .border_l(px(2.0))
            .border_color(colors().rule)
            .pl(L - px(2.0))
            .child(inner)
            .into_any_element()
    })
}

fn section_rule() -> impl IntoElement {
    kit::rule()
        .absolute()
        .top_full()
        .left_0()
        .mt(SECTION_RULE_GAP)
}

pub(super) fn runs(looks: &[(Range<usize>, parse::Look)]) -> Vec<TextRun> {
    let run = |(range, look): &(Range<usize>, parse::Look)| {
        let (family, weight) = if look.icon {
            (icons::FAMILY, FontWeight::NORMAL)
        } else {
            (look.role.family_name(), look.role.weight())
        };
        let slant = look.slant || look.role.style() == FontStyle::Italic;
        let style = if slant {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        TextRun {
            len: range.len(),
            font: crate::gui::theme::font(family, weight, style),
            color: look.color,
            background_color: look.fill,
            underline: look.underline.then_some(UnderlineStyle {
                thickness: HAIRLINE_WIDTH,
                color: Some(look.color),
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
    pub fn part(&self, name: impl Into<String>) -> ElementId {
        child(&self.doc.id, name.into())
    }

    pub fn recorder(&self, at: usize) -> Option<source::Recorder> {
        Some(source::Recorder {
            presses: self.presses.clone()?,
            block: at,
        })
    }

    /// The handle of the control in block `at`. The next frame builds the rows beside it.
    pub fn focus(&self, at: usize, control: Control, window: &Window, cx: &mut App) -> FocusHandle {
        self.kept.update(cx, |kept, cx| {
            let focus = kept.focus.entry(control);
            let focus = focus
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            if focus.is_focused(window) {
                kept.focused = Some(at);
            }
            focus
        })
    }

    /// Whether a row has a control that Tab reaches.
    pub fn stops(&self, row: &Row) -> bool {
        let doc = &self.doc;
        let linked = |links: &[parse::Link]| {
            let repair = doc.on_missing_link.is_some();
            let shown =
                |link: &parse::Link| repair || !matches!(link.target, LinkTarget::Missing(_));
            doc.column.is_some() && links.iter().any(shown)
        };
        self.blocks[row.blocks.clone()]
            .iter()
            .any(|block| match block {
                Block::Paragraph(p) => {
                    linked(&p.links)
                        || p.fold.is_some()
                        || (doc.on_task_press.is_some() && p.task_source.is_some())
                }
                Block::Section { fold, .. } => fold.is_some(),
                Block::Figures(figures, _) => doc.column.is_some() && !figures.is_empty(),
                Block::Table(table) => {
                    matches!(table.roll(), Some(Ok(_)))
                        || table.rows.iter().flatten().any(|cell| linked(&cell.links))
                }
                Block::Embed(embed) => embed.interactive(),
                _ => false,
            })
    }

    fn heading_row(&self, row: &Row) -> bool {
        let heading = |block: &Block| matches!(block, Block::Heading(_));
        self.doc.heading_folds.is_some()
            && row.quotes == 0
            && self.blocks[row.blocks.clone()].iter().any(heading)
    }

    /// A paragraph, a rule or a heading keeps the prose measure beside wide tables.
    fn measured(&self, element: Div) -> Div {
        element.when_some(self.prose_measure, |element, measure| {
            element.max_w(measure)
        })
    }

    pub fn row(
        self: &Rc<Self>,
        row: &Row,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let heading_row = self.heading_row(row);
        let mut elements: Vec<AnyElement> = Vec::with_capacity(row.blocks.len());
        for at in row.blocks.clone() {
            elements.extend(self.block(at, heading_row, window, cx));
        }
        let inner = match elements.len() {
            0 => return None,
            1 => elements.pop()?,
            _ => v_flex().children(elements).into_any_element(),
        };
        Some(quoted(inner, row.quotes))
    }

    /// The mark of a table that shows its roll controls takes no room of its own.
    fn roll_mark(&self, at: usize) -> bool {
        let mark = |at: usize| matches!(self.blocks.get(at), Some(Block::Managed(name)) if name == "Splat rolls");
        let at = if mark(at) { at } else { at.wrapping_sub(1) };
        self.doc.on_table.is_some()
            && mark(at)
            && matches!(self.blocks.get(at + 1), Some(Block::Blank))
            && matches!(self.blocks.get(at + 2), Some(Block::Table(_)))
    }

    fn block(
        self: &Rc<Self>,
        at: usize,
        heading_row: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let block = &self.blocks[at];
        let source = self.source[at].as_ref();
        let lines = source.map_or(1, |source| source.lines.len().max(1));
        let written = !self.doc.view.is_reader();
        let line = Type::Prose.line_px();
        let muted = |words: String| div().w_full().h(line).child(kit::secondary_text(words));
        Some(match block {
            Block::Gap(gap) => kit::gap(*gap).into_any_element(),
            Block::Blank | Block::Managed(_) if self.roll_mark(at) => return None,
            Block::Blank | Block::Hidden { comment: false } => {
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
                let below = if self.doc.mode == Mode::Tile && !heading {
                    S
                } else {
                    self.spacing
                };
                let rule = if *heading && !self.doc.heading_rules {
                    div().h(HAIRLINE_WIDTH).into_any_element()
                } else {
                    kit::rule().into_any_element()
                };
                let row = self.measured(div().w_full()).pb(below);
                row.child(self.source_block(at, rule)).into_any_element()
            }
            // A comment on many lines draws as one.
            Block::Paragraph(p) if lines > 1 && p.words.text.trim() == parse::COMMENT_MARK => {
                self.source_block(at, muted(parse::COMMENT_MARK.to_owned()))
            }
            Block::Paragraph(p) => {
                let spaced = !written
                    && !matches!(self.doc.mode, Mode::Row { .. })
                    && (self.doc.mode != Mode::Dense || at + 1 != self.blocks.len());
                self.measured(v_flex())
                    .when(p.code_block, |body| {
                        body.rounded(RADIUS_CONTROL)
                            .border_l(HAIRLINE_WIDTH)
                            .border_r(HAIRLINE_WIDTH)
                            .border_color(colors().rule)
                            .px(S)
                    })
                    .child(self.paragraph(at, p, heading_row, window, cx))
                    .when(spaced, |body| {
                        body.pb(self.spacing).child(kit::gap(p.after))
                    })
                    .when(written, |body| body.min_h(p.words.line * lines as f32))
                    .when(p.section_rule && self.doc.heading_rules, |body| {
                        body.relative().child(section_rule())
                    })
                    .into_any_element()
            }
            Block::Section {
                title,
                look,
                first,
                fold,
            } => {
                let heading = if *look == SectionLook::Entry && self.doc.heading_rules {
                    kit::ruled_heading(title.clone(), *first).into_any_element()
                } else {
                    let top = *first || fold.is_some();
                    kit::heading(kit::Heading::Section(title), top).into_any_element()
                };
                let heading = match fold {
                    Some(fold) => {
                        let title = (title.as_str(), Type::Section.line_px());
                        self.folding(at, title, fold, heading, window, cx)
                    }
                    None if heading_row => fold::title(heading, None),
                    None => heading,
                };
                let row = self
                    .measured(div().w_full().relative())
                    .when(fold.is_some() && !first, |row| row.pt(XL))
                    .child(select::labels(at))
                    .child(heading);
                self.source_block(at, row)
            }
            Block::Figures(figures, caption) => {
                self.source_block(at, self.figures(at, figures, caption, window, cx))
            }
            Block::Table(table) => match self.table_width {
                Some(width) => {
                    let laid = self.laid_table(at, table, width, window, cx);
                    self.table(at, table, &laid, None, window, cx)
                }
                None => div().h(Type::Stat.line_px()).into_any_element(),
            },
            Block::Fields(rows) => self.source_block(at, self.fields(at, rows)),
            Block::Embed(embed) => {
                let element = self.embed(embed, cx);
                let outside = self
                    .presses
                    .clone()
                    .filter(|_| written && embed.interactive());
                self.measured(div().w_full().relative())
                    .when_some(outside, |row, presses| {
                        row.child(source::position(move |bounds| presses.ignore(bounds)))
                    })
                    .pb(self.spacing)
                    .child(self.source_block(at, element))
                    .into_any_element()
            }
            Block::QuoteStart | Block::QuoteEnd | Block::Heading(_) | Block::Anchor(_) => {
                return None;
            }
        })
    }

    /// Record where a block that draws no words of its own is.
    fn source_block(&self, at: usize, element: impl IntoElement) -> AnyElement {
        let element = element.into_any_element();
        let Some((presses, block)) = self.recorder(at).zip(self.source[at].as_ref()) else {
            return element;
        };
        let range = block.range.clone();
        let (lines, look) = match &self.blocks[at] {
            Block::Blank | Block::Hidden { comment: false } => (block.lines.clone(), Look::Blank),
            Block::Rule { .. } => (block.lines.clone(), Look::Whole),
            Block::Fields(_) => (Vec::new(), Look::Whole),
            _ => (
                block.lines.first().copied().into_iter().collect(),
                Look::Whole,
            ),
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
        at: usize,
        paragraph: &Paragraph,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement> {
        let act = self.doc.on_task_press.clone()?;
        let (byte, done) = (paragraph.task_source?, paragraph.task?);
        let focus = self.focus(at, byte, window, cx);
        let name = SharedString::from(task_name(done, &paragraph.words.text));
        let control = div()
            .id(self.part(format!("task-{byte}")))
            .absolute()
            .right_0()
            .top((paragraph.words.line - MIN_TARGET) / 2.0)
            .size(MIN_TARGET)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .role(gpui::Role::CheckBox)
            .aria_label(name.clone())
            .aria_toggled(gpui::accesskit::Toggled::from(done))
            .on_click(pressed(move |window, cx| {
                act(TaskAct { at: byte, done }, window, cx);
                window.refresh();
            }));
        let control = source::control(control, self.presses.as_ref());
        let control = focus::tab_stop(control, &focus, Ring::Border, window, cx);
        Some(kit::target(control, name))
    }

    /// Another note's words, with the link to it.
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
            Embedded::Summary(words) => {
                return kit::secondary_text(words.clone()).into_any_element();
            }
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
        let reader = self
            .doc
            .embed_reader(&self.kept, embed, self.doc.given.clone(), cx);
        let link = kit::Link::object(from, caption, to)
            .small()
            .wrap()
            .on_click(move |_, window, cx| match &host.0 {
                Some(action) => action(&file, window, cx),
                None => follow::follow(&draw.doc, &target, opens.as_ref(), window, cx),
            });
        let muted = |words| kit::text(Type::Small, colors().muted, words).flex_none();
        let from = kit::h_flex()
            .min_w_0()
            .gap(S)
            .child(muted("From"))
            .child(link);
        let state = kit::h_flex()
            .gap(XS)
            .child(muted("Read only"))
            .children(edit);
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
            .child(wrapping_row().gap_x(M).child(from).child(state))
            .child(reader)
            .child(select::end())
            .into_any_element()
    }

    /// The fold control to the left of a heading or a callout's title.
    fn folding(
        &self,
        at: usize,
        (title, line): (&str, Pixels),
        mark: &FoldMark,
        words: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let c = colors();
        let focus = self.focus(at, mark.control, window, cx);
        let folds = self.doc.heading_folds.as_ref();
        let (heading, name, open) = match mark.key {
            FoldOf::Heading(line) => {
                let hidden = |folds: &super::HeadingFolds| {
                    folds
                        .hidden
                        .binary_search_by_key(&line, |(start, _)| *start)
                        .is_ok()
                };
                (true, section_fold_name(title), !folds.is_some_and(hidden))
            }
            FoldOf::Callout(_) => (false, fold_name(title), mark.open),
        };
        let (kept, key) = (self.kept.clone(), mark.key);
        let on_heading = folds.map(|folds| folds.on_press.clone());
        let control = div()
            .id(self.part(format!("fold-{}", mark.control)))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(MIN_TARGET)
            .when(!heading, |control| {
                control.mt(((line - MIN_TARGET) / 2.0).max(px(0.0)))
            })
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .text_color(c.muted)
            .hover(|style| style.text_color(c.text))
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(name.clone()))
            .child(div().icon_font(Type::Small).child(fold::caret(open)))
            .on_click(pressed(move |window, cx| {
                match key {
                    FoldOf::Callout(key) => kept.update(cx, |kept, _| {
                        if !kept.flipped.remove(&key) {
                            kept.flipped.insert(key);
                        }
                    }),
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
        if focus.is_focused(window) {
            control = kit::target(control, format!("{FOCUSED}{name}"));
        }
        let control = kit::target(control, name);
        if heading {
            return fold::title(words, Some((line, control.into_any_element())));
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
        heading_row: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let words = self.words(at, paragraph, window, cx);
        let words = match &paragraph.fold {
            Some(fold) => {
                let title = (paragraph.words.text.as_str(), paragraph.words.line);
                self.folding(at, title, fold, words, window, cx)
            }
            None if heading_row && paragraph.depth == 0 => fold::title(words, None),
            None => words,
        };
        if paragraph.lead.is_none() && paragraph.depth == 0 {
            return words;
        }
        self.marked(at, paragraph, true, words, window, cx)
    }

    /// A list item: its mark in a column of its own. The editor's open item records no mark.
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
                    source::position(move |bounds| {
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
                .children(self.task_box(at, paragraph, window, cx))
        });
        let room = match self.doc.mode {
            Mode::Row { .. } => px(0.0),
            _ => XL * paragraph.depth as f32,
        };
        flex_row()
            .child(
                flex_row()
                    .flex_none()
                    .min_w(room)
                    .justify_end()
                    .children(mark),
            )
            .child(div().flex_1().min_w_0().child(words))
            .into_any_element()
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
            let record = source::position(move |bounds| {
                recorder.row(bounds, range.clone(), start..range.end, Look::Blank);
            });
            return block.h(*line).child(record).into_any_element();
        }
        let shown = SharedString::from(text.clone());
        let styled = StyledText::new(shown.clone()).with_runs(runs(looks));
        let id = self.part(format!("words-{at}"));
        let mut part = words::Words::new(id, select::cell(shown.clone(), styled, at, 0, None));
        if let Some((recorder, source)) = recording {
            part = part.source(recorder, source.range.clone(), map.clone());
        }
        #[cfg(test)]
        let block = kit::shown_text(block, text);
        if paragraph.links.is_empty() {
            return block.child(part).into_any_element();
        }
        let part = self.linked_words(at, &paragraph.links, &shown, part, window, cx);
        kit::target(block.child(part), shown).into_any_element()
    }

    pub fn linked_words(
        self: &Rc<Self>,
        at: usize,
        links: &[parse::Link],
        text: &SharedString,
        mut part: words::Words,
        window: &mut Window,
        cx: &mut App,
    ) -> words::Words {
        let mut entry = 0;
        for link in links {
            let words = text[link.range.clone()].trim();
            let mut range = link.range.clone();
            if matches!(link.target, LinkTarget::Missing(_)) {
                if self.doc.on_missing_link.is_none() {
                    continue;
                }
                // The warning icon is part of the target.
                let before = text[..range.start].trim_end().strip_suffix(icons::WARN);
                range.start = before.map_or(range.start, str::len);
            } else if self.doc.entries {
                let gap = &text[entry..range.start];
                let blank = |c: char| c.is_whitespace() && c != '\u{a0}';
                range.start = entry + gap.rfind(blank).map_or(0, |at| at + 1);
                entry = range.end;
            }
            let place = self.link_target(at, link, words.to_owned().into(), window, cx);
            part = part.link(range, place);
        }
        part
    }

    /// A target over each line of a link. The first takes the keyboard.
    fn link_target(
        self: &Rc<Self>,
        at: usize,
        link: &parse::Link,
        words: SharedString,
        window: &mut Window,
        cx: &mut App,
    ) -> words::PlaceLink {
        let doc = &self.doc;
        let (target, control) = (link.target.clone(), link.control);
        let focus = self.focus(at, control, window, cx);
        let ring = focus.is_focused(window) && window.last_input_was_keyboard();
        let due = doc.column.is_some() && focus::due(&focus, window, cx);
        let name = follow::accessible_name(doc, &words, &target);
        let to = match &doc.destinations {
            Some(resolve) => resolve(&target, doc.file.as_ref(), cx),
            None => follow::destination(doc, &target),
        };
        let link_id = self.part(format!("card-{control}"));
        let card = to.clone().map(|to| {
            let to = link_card::Subject::Link(to);
            let keyboard = link_card::keyboard_on(&focus, window);
            let drawn = link_card::prepare(&link_id, &to, keyboard, window, cx);
            (to, drawn)
        });
        let answer = doc
            .ctx
            .clone()
            .filter(|_| matches!(target, LinkTarget::Roll(_)));
        let modes = follow::modes(doc, &target);
        let press: kit::OnAct = {
            let (draw, focus, target) = (self.clone(), focus.clone(), target.clone());
            Rc::new(move |window, cx| {
                let doc = &draw.doc;
                match (&target, &doc.on_missing_link, &doc.ctx) {
                    (LinkTarget::Missing(_), Some(repair), _) => {
                        return repair(control, window, cx);
                    }
                    (LinkTarget::Roll(_), _, Some(ctx)) if doc.on_target.is_none() => {
                        roll_link::pressed(ctx, &focus);
                    }
                    _ => {}
                }
                follow::follow(doc, &target, to.as_ref(), window, cx);
            })
        };
        let draw = self.clone();
        Box::new(move |lines: Vec<Bounds<Pixels>>| {
            let presses = draw.presses.as_ref();
            let editable = presses.filter(|_| target.editable());
            let whole = lines.iter().copied().reduce(|a, b| a.union(&b));
            let layer = card.as_ref().zip(whole).and_then(|((_, drawn), whole)| {
                link_card::layer(drawn, Some(whole), editable.is_some())
            });
            let place = |(line, bounds): (usize, &Bounds<Pixels>)| {
                let height = bounds.size.height.max(MIN_TARGET);
                let width = bounds.size.width.max(MIN_TARGET);
                let id = draw.part(format!("link-{control}-{line}"));
                let press = press.clone();
                let mut element = div()
                    .id(id.clone())
                    .absolute()
                    .left(bounds.left() - (width - bounds.size.width) / 2.0)
                    .top(bounds.top() - (height - bounds.size.height) / 2.0)
                    .w(width)
                    .h(height)
                    .cursor_pointer()
                    .on_click(pressed(move |window, cx| press(window, cx)));
                if let Some(presses) = editable {
                    let (presses, focus) = (presses.clone(), focus.clone());
                    element = element.child(kit::on_paint(move |bounds, _, _| {
                        presses.link(bounds, control, focus);
                    }));
                }
                if ring {
                    // Outside the words, so the ring covers no letter.
                    let ring = div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(-XS / 2.0)
                        .right(-XS / 2.0);
                    element = element.child(
                        ring.rounded(RADIUS_CONTROL)
                            .border(FOCUS_WIDTH)
                            .border_color(colors().focus),
                    );
                }
                element = source::control(element, presses);
                if let Some((to, drawn)) = &card {
                    element = link_card::hook(element, link_id.clone(), id, to.clone(), drawn);
                } else if let Some(tip) = follow::hint(&target) {
                    element = element.tooltip(kit::tooltip::tip(tip.into()));
                }
                if line > 0 {
                    return element.into_any_element();
                }
                if let Some(ask) = &modes {
                    let inspired = answer.as_ref().is_some_and(crate::rolls::inspired);
                    let focus = Some(focus.clone());
                    element =
                        roll_link::modes(element, link_id.clone(), ask.clone(), focus, inspired);
                }
                // Tab reaches a link only where it can come into view.
                if draw.doc.column.is_some() {
                    element = focus::tab_stop_due(element, &focus, Ring::None, due);
                }
                element = element
                    .role(gpui::Role::Link)
                    .aria_label(SharedString::from(name.clone()))
                    .children(roll_link::result(answer.as_ref(), &focus));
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
        let mut column = v_flex().gap(XS).pb(XS);
        for parse::Figure { path, control } in figures {
            // A row keeps no height until its image is there.
            let resource = gpui::Resource::Path(path.as_path().into());
            if window
                .use_asset::<gpui::ImgResourceLoader>(&resource, cx)
                .is_none()
            {
                let row = rows::row_of(&self.rows, at);
                self.kept.read(cx).heights.borrow_mut().loading(row);
            }
            let focus = self.focus(at, *control, window, cx);
            let (kept, opener) = (self.kept.clone(), focus.clone());
            let shown = (path.clone(), name.clone());
            let figure = div()
                .id(self.part(format!("figure-{control}")))
                .max_w_full()
                .rounded(RADIUS_CONTROL)
                .relative()
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(format!("{name}, open full size")))
                .on_click(pressed(move |window, cx| {
                    let (path, name) = shown.clone();
                    let open = viewer::Viewing::open(path, name, opener.clone(), window, cx);
                    kept.update(cx, |kept, _| kept.viewing = Some(open));
                    window.refresh();
                }))
                .child(
                    img(path.clone())
                        .max_w_full()
                        .max_h(px(520.0))
                        .object_fit(ObjectFit::Contain),
                );
            let mut figure = source::control(figure, self.presses.as_ref());
            if self.doc.column.is_some() {
                figure = focus::tab_stop(figure, &focus, Ring::Border, window, cx);
            }
            column = column.child(kit::target(figure, name.clone()));
        }
        column.into_any_element()
    }

    /// The editor's open block in place of the rows it covers.
    pub fn hole(
        self: &Rc<Self>,
        hole: Hole,
        drawn: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> placed::HoleRow {
        let Hole { range, element } = hole;
        let mut covered = rows::in_range(&self.rows, &range);
        // An open item starts at its words; the row draws its mark.
        let item = covered.start.checked_sub(1).and_then(|row| {
            let starts = |at: &usize| matches!(&self.blocks[*at], Block::Paragraph(p) if p.words_at == Some(range.start));
            Some((row, self.rows[row].blocks.clone().find(starts)?))
        });
        let mut element = element;
        if let Some((row, at)) = item
            && let Block::Paragraph(p) = &self.blocks[at]
        {
            covered = row..covered.end.max(row + 1);
            element = self.marked(at, p, false, element, window, cx);
        }
        let area = div().id(self.part("hole")).w_full().child(element);
        let area = source::control(area, self.presses.as_ref()).into_any_element();
        let blocks = match self.rows.get(covered.start) {
            Some(row) => row.blocks.clone(),
            None => 0..0,
        };
        let covered =
            covered.start.clamp(drawn.start, drawn.end)..covered.end.clamp(drawn.start, drawn.end);
        let quotes = self.rows.get(covered.start).map_or(0, |row| row.quotes);
        let place = |element: AnyElement| placed::HoleRow {
            covered: covered.clone(),
            element: v_flex()
                .w_full()
                .child(quoted(element, quotes))
                .into_any_element(),
        };
        let editor = self.doc.table_editor.as_ref();
        if let Some((editor, cell)) = editor.and_then(|editor| Some((editor, editor.active?)))
            && let Some(width) = self.table_width
        {
            for at in blocks.clone() {
                let Block::Table(table) = &self.blocks[at] else {
                    continue;
                };
                let laid = self.laid_table(at, table, width, window, cx);
                if laid
                    .grid
                    .as_ref()
                    .is_some_and(|grid| grid.range.start == cell.table)
                {
                    self.kept
                        .update(cx, |kept, _| kept.editing = Some((width, laid.clone())));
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
        // One open heading keeps its fold control and its rule.
        if covered.len() == 1 {
            for at in blocks {
                if let Block::Paragraph(p) = &self.blocks[at]
                    && let Some(fold) = &p.fold
                    && fold.key == FoldOf::Heading(range.start)
                {
                    let title = (p.words.text.as_str(), p.words.line);
                    let heading = self.folding(at, title, fold, area, window, cx);
                    let rule = p.section_rule && self.doc.heading_rules;
                    let row = self.measured(div().w_full().relative()).child(heading);
                    return place(
                        row.when(rule, |r| r.child(section_rule()))
                            .into_any_element(),
                    );
                }
            }
        }
        let first = self.rows.get(covered.start).filter(|_| !covered.is_empty());
        if first.is_some_and(|row| self.heading_row(row)) {
            return place(fold::title(area, None));
        }
        place(area)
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

/// A field row's name and value as drawn, copied and searched.
pub(super) fn field_row(row: &[String]) -> [String; 2] {
    let cell = |at: usize| row.get(at).map_or("", |cell| cell.trim());
    [
        cell(0).replace('_', " "),
        parse::display_field_value(cell(1)),
    ]
}
