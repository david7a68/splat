//! The page title and count stay together. Give the actions one natural width, so they
//! move below the title as a group before any one of them wraps to a further line.
use crate::design;
use crate::gui::kit::{self, flex_row, v_flex, wrapping_row};
use crate::gui::theme::{Density, L, LINE_GAP, S, Type, XS, colors};
use gpui::{
    AnyElement, Div, IntoElement, ParentElement, Pixels, SharedString, Styled, div,
    prelude::FluentBuilder, px,
};

/// Convert a control while its leading edge is still known. When the first action
/// changes, its spacing follows the visible edge of the new control.
pub struct Action {
    element: AnyElement,
    inset: Pixels,
}

trait Control: IntoElement {
    /// The distance from the target's edge to its first visible mark.
    fn inset(&self) -> Pixels {
        px(0.)
    }
}

impl Control for kit::Button {
    fn inset(&self) -> Pixels {
        if self.is_quiet() {
            self.padding()
        } else {
            px(0.)
        }
    }
}

impl Control for kit::MenuButton {
    fn inset(&self) -> Pixels {
        self.button_trigger().map_or(px(0.), Control::inset)
    }
}

impl Control for kit::Segmented {
    fn inset(&self) -> Pixels {
        S
    }
}

impl Control for kit::Link {}
impl Control for kit::Switch {}
impl Control for kit::StatusMenu {}
impl Control for kit::status::StatusLink {}
impl Control for kit::Popover {}
// A status or a group of related controls such as Record and its settings link.
impl Control for Div {}

impl<T: Control> From<T> for Action {
    fn from(control: T) -> Self {
        Self {
            inset: control.inset(),
            element: control.into_any_element(),
        }
    }
}

/// A page title with optional muted context on its baseline, then its controls.
pub fn page_header(
    title: impl Into<SharedString>,
    context: Option<SharedString>,
    actions: Vec<Action>,
) -> Div {
    let context = context.map(|words| kit::secondary_text(words).into_any_element());
    page_header_with(title, context, actions)
}

/// A manual disk read belongs at the end of the page title. Keep the button private
/// so a form or a menu cannot put the same action somewhere else.
pub struct Reload(super::Button);

impl Reload {
    pub fn new(
        id: &'static str,
        hint: &'static str,
        blocked: Option<impl Into<SharedString>>,
        action: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        Self(
            super::Button::quiet(id, "Reload from disk")
                .icon(crate::gui::icons::REFRESH)
                .hint(hint)
                .blocked(blocked)
                .on_click(action),
        )
    }
}

pub fn with_reload(
    title: impl Into<SharedString>,
    context: Option<SharedString>,
    mut actions: Vec<Action>,
    reload: Option<Reload>,
) -> Div {
    if let Some(Reload(button)) = reload {
        actions.push(button.into());
    }
    page_header(title, context, actions)
}

/// A page whose context has its own treatment, such as a status with an icon.
pub fn page_header_with(
    title: impl Into<SharedString>,
    context: Option<AnyElement>,
    actions: Vec<Action>,
) -> Div {
    let heading = flex_row()
        .flex_wrap()
        .items_baseline()
        .gap_x(S + XS)
        .gap_y(XS)
        .flex_none()
        .max_w_full()
        .child(kit::text(Type::Title, colors().text, title).max_w_full())
        .children(context.map(|context| div().max_w_full().child(context)));
    planned_header(heading, actions, None, 0)
}

/// The title, auxiliary actions and an action group that changes in place.
/// The final group stays together (for example, Stop and More). On two lines
/// the auxiliary actions can share the title's line, down to its minimum.
#[derive(Clone, Copy, Debug)]
pub struct HeaderWidths {
    pub heading: Pixels,
    pub minimum: Pixels,
    pub lead: Pixels,
    pub tools: Pixels,
    pub last: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeaderPlan {
    Inline,
    Below,
    BesideTitle,
    Separate,
}

impl HeaderPlan {
    pub fn extra_rows(self) -> usize {
        match self {
            Self::Inline => 0,
            Self::Below | Self::BesideTitle => 1,
            Self::Separate => 2,
        }
    }
}

impl HeaderWidths {
    pub fn lead(first: &kit::Button) -> Pixels {
        L - first.inset()
    }

    /// Prefer whole groups. When they cannot share the second line, put
    /// the tools beside the title if the title still shows its number.
    pub fn plan(self, end: Pixels, title_room: Pixels) -> HeaderPlan {
        let placement = design::title_placement(
            self.heading.into(),
            self.lead.into(),
            &[self.tools.into(), self.last.into()],
            end.into(),
            end.into(),
        );
        match placement {
            design::TitlePlacement::OnTitle => HeaderPlan::Inline,
            design::TitlePlacement::Under(rows) if rows.len() == 1 => HeaderPlan::Below,
            _ if self.minimum + XS + self.tools <= title_room => HeaderPlan::BesideTitle,
            _ => HeaderPlan::Separate,
        }
    }
}

/// A title that is itself a control, such as the session picker or title editor.
/// When the actions belong to the last column, keep them over it even when
/// they wrap below the heading. A wider group borrows space to its left.
pub fn planned_header(
    heading: Div,
    actions: Vec<Action>,
    last_column: Option<(Pixels, Pixels)>,
    extra_rows: usize,
) -> Div {
    let mut row = wrapping_row()
        .min_h(Density::Scan.control())
        .gap_y(XS)
        .child(heading);
    if let Some(first) = actions.first() {
        let gap = L - first.inset;
        row = row.gap_x(gap).child(action_group(actions).when_some(
            last_column,
            |group, (width, needed)| {
                // Grow into the last column only after the title takes
                // its natural width. In a narrow column align the end
                // of the group instead of wrapping the controls early.
                group.ml_auto().when(width >= needed + gap, |group| {
                    group.flex_grow(1.).max_w(width - gap)
                })
            },
        ));
    }
    if extra_rows > 0 {
        row = row
            .min_h(Density::Glance.control() + (XS + Density::Scan.control()) * extra_rows as f32);
    }
    v_flex()
        .w_full()
        .flex_none()
        .child(row)
        .child(kit::rule().mt(LINE_GAP))
        .child(kit::gap(L))
}

/// A group that shares the title line when another group needs its own line.
pub fn action_group(actions: Vec<Action>) -> Div {
    wrapping_row()
        .flex_none()
        .max_w_full()
        .gap(px(design::ACTION_GAP))
        .children(actions.into_iter().map(|action| action.element))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::Seed;
    use crate::gui::{harness::layout_resized, icons};
    use std::rc::Rc;

    /// Simulate a page beside a reference pane. At the smallest width, even the
    /// complete row of controls needs two lines. At the default width they fit
    /// below the title. On a desktop all the controls fit beside the count.
    #[test]
    fn page_actions_move_together_before_wrapping() {
        #[derive(Debug)]
        struct View {
            action_rows: usize,
            header_height: Pixels,
            entries: usize,
        }
        let views = layout_resized(
            "kit-page-header",
            Seed::Empty,
            |shell| {
                shell.show_preview(Rc::new(|_, _, _| {
                    let actions = vec![
                        kit::Button::secondary("new", "New entry")
                            .icon(icons::ADD)
                            .into(),
                        kit::Button::quiet("read", "Reload from disk")
                            .icon(icons::REFRESH)
                            .into(),
                        kit::Button::quiet("manage", "Manage packages…").into(),
                        kit::Button::quiet("open", "Open folder").into(),
                    ];
                    let header =
                        page_header("Campaign library", Some("20,000 entries".into()), actions);
                    let menu = kit::MenuButton::new(
                        "file-menu",
                        kit::Button::quiet("file-choice", "Files").icon(icons::DOCUMENT),
                    )
                    .item(kit::MenuItem::new("Open folder"));
                    let entries = v_flex().children((1..=120).map(|n| {
                        kit::target(
                            kit::body_text(format!("Chronicle {n}")),
                            format!("id:chronicle-{n}"),
                        )
                    }));
                    let column = || v_flex().flex_1().min_w_0().h_full();
                    flex_row()
                        .size_full()
                        .gap(L)
                        .child(
                            column().child(kit::target(header, "Page header")).child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .child(kit::scroll_column("entries", entries)),
                            ),
                        )
                        .child(
                            column()
                                .child(page_header("Packages", None, vec![menu.into()]))
                                .child(kit::body_text("Chronicles of Ashford")),
                        )
                        .into_any_element()
                }));
            },
            |shell| {
                let header = shell.expect_unclipped("Page header");
                let title = shell.text_bounds(|s| s == "Campaign library").unwrap();
                let count = shell.text_bounds(|s| s == "20,000 entries").unwrap();
                let menu = shell.expect_unclipped("id:file-choice");
                let packages = shell.text_bounds(|s| s == "Packages").unwrap();
                assert_eq!(menu.left() - packages.right(), L - S);
                assert!(title.right() < count.left() && count.right() <= header.right());
                // The probe measures inside the border. Use the whole frame for New
                // entry, the only bordered action, when comparing edges and gaps.
                let buttons = [
                    shell
                        .expect_unclipped("id:new")
                        .dilate(crate::gui::theme::HAIRLINE_WIDTH),
                    shell.expect_unclipped("id:read"),
                    shell.expect_unclipped("id:manage"),
                    shell.expect_unclipped("id:open"),
                ];
                for button in &buttons {
                    assert!(
                        button.left() >= header.left() && button.right() <= header.right(),
                        "the whole target {button:?} must fit in {header:?}"
                    );
                }
                let first = buttons[0];
                let inline = first.top() < title.bottom();
                if inline {
                    assert_eq!(first.left() - count.right(), L);
                } else {
                    assert_eq!(first.left(), title.left());
                    assert!(first.top() >= count.bottom());
                }
                let mut action_rows = usize::from(!inline);
                for pair in buttons.windows(2) {
                    let (before, after) = (pair[0], pair[1]);
                    if before.top() == after.top() {
                        assert_eq!(after.left() - before.right(), XS);
                    } else {
                        assert!(!inline && after.top() >= before.bottom());
                        action_rows += 1;
                        assert_eq!(after.left(), title.left());
                        assert!(before.right() + XS + after.size.width > header.right());
                    }
                }
                View {
                    action_rows,
                    header_height: header.size.height,
                    entries: shell.whole_rows("chronicle-"),
                }
            },
        );
        assert_eq!(views.minimum.action_rows, 2, "{views:?}");
        assert_eq!(views.narrow.action_rows, 2, "{views:?}");
        assert_eq!(views.compact.action_rows, 1, "{views:?}");
        for wide in [&views.desktop, &views.tall, &views.full_4k] {
            assert_eq!(wide.action_rows, 0, "{views:?}");
        }
        assert!(
            views.minimum.entries > 0
                && views.desktop.entries > views.narrow.entries
                && views.tall.entries > views.desktop.entries,
            "a shorter header and a taller window each show more entries: {views:?}"
        );
        assert_eq!(
            views.tall.header_height, views.full_4k.header_height,
            "one line is the limit"
        );
    }
}
