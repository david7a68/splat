//! Both halves stay available when folded. Picking a view also opens it.
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::sessions::page::Panel;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};

pub(super) const MENU: &str = "left-panel-menu";

fn label(panel: Panel) -> &'static str {
    match panel {
        Panel::Compare => "Compare",
        Panel::Editor => "Editor",
        Panel::Outline => "Outline",
        Panel::Canvas => "Canvas",
        Panel::Recordings => "Recordings",
        Panel::List => "All sessions",
    }
}

pub(super) fn render(
    root: &SplatRoot,
    selected: Panel,
    visible: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let name = if visible {
        "Hide left panel"
    } else {
        "Show left panel"
    };
    let toggle = kit::IconButton::new("left-panel-toggle", icons::SESSION_LIST, name)
        .hint(format!("{name} (Ctrl+Shift+\\)"))
        .selected(visible)
        .on_click(kit::clicked(cx, |root| root.app.sessions.gv_toggle_panel()));
    let available = super::comparison::available(root);
    let count = root.app.sessions.gv_notes().len();
    let recordings = root.app.sessions.recordings.len();
    let entity = cx.weak_entity();
    let menu = kit::MenuButton::new(
        MENU,
        kit::Button::quiet(
            "left-panel-view",
            if visible { label(selected) } else { "Panel" },
        )
        .density(theme::Density::Read)
        .name("Left panel view")
        .icon_after(icons::DOWN),
    )
    .items_when_open(move || {
        use Panel::*;
        let item = |panel, icon| {
            let entity = entity.clone();
            let item = kit::MenuItem::new(label(panel)).on_click(move |_, _, cx| {
                let _ = entity.update(cx, |root, cx| {
                    root.app.sessions.gv_choose_panel(panel);
                    cx.notify();
                });
            });
            if visible && selected == panel {
                item.checked(true)
            } else {
                item.icon(icon)
            }
        };
        vec![
            item(Compare, icons::LIBRARY)
                .detail("Read another session")
                .blocked((!available).then_some("Add another session to compare.")),
            item(Editor, icons::EDIT).detail("Edit this note in two places"),
            item(Outline, icons::OUTLINE).detail("Jump to a section"),
            item(Canvas, icons::SCREEN).detail("Arrange notes beside the draft"),
            item(Recordings, icons::RECORD).detail(if recordings == 0 {
                "No audio yet".to_owned()
            } else {
                crate::design::count(recordings, "recording", "recordings")
            }),
            item(List, icons::SESSIONS).rule_before().detail(format!(
                "{} · Ctrl+\\",
                crate::design::count(count, "session", "sessions")
            )),
        ]
    });
    kit::h_flex()
        .flex_none()
        .rounded(theme::RADIUS_CONTROL)
        .border(theme::HAIRLINE_WIDTH)
        .border_color(theme::colors().rule)
        .child(toggle)
        .child(menu)
        .into_any_element()
}
