//! The session list (`Sessions::list_pane`): one row per note, its title wrapping over its date
//! and recording state, `Playing` on the current session's row. It waits while the open note's
//! unsaved words need a choice.
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*,
};
use theme::{Density, M, S, Type, XS, colors};

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let locked = root.app.sessions.gv_locked();
    let rows = root.app.sessions.gv_list_rows();
    let elements = rows.iter().map(|row| {
        let title_ty = if row.selected {
            Type::Strong
        } else {
            Type::Body
        };
        let mut detail = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_baseline()
            .gap_x(XS)
            .ty_small();
        if let Some(file) = &row.file {
            detail = detail.child(kit::text(Type::Small, c.muted, file.clone()).w_full());
        }
        // The date stays beside a recording state; the line wraps when the row is narrow.
        let mut spoken = row.detail.clone();
        detail = detail.child(kit::text(Type::Small, c.muted, row.detail.clone()));
        if let Some(state) = row.state {
            let look = kit::Status::new(state.icon, state.word, theme::color(state.word_color()))
                .icon_color(theme::color(state.icon_color()));
            detail = detail
                .child(kit::text(Type::Small, c.muted, "·"))
                .child(kit::status(&look));
            spoken = format!(
                "{} · {}",
                row.detail,
                row.spoken.clone().unwrap_or_else(|| state.word.to_owned())
            );
        }
        if row.playing {
            detail = detail
                .child(kit::text(Type::Small, c.muted, "·"))
                .child(kit::text(
                    Type::Small,
                    c.muted,
                    format!("{} Playing", icons::RUN),
                ));
            spoken.push_str(" · Playing");
        }
        let name = match &row.file {
            Some(file) => format!("{} · {file}\n{spoken}", row.title),
            None => format!("{} · {spoken}", row.title),
        };
        let id = row.id;
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .py(M / 2.0)
            .child(kit::text(title_ty, c.text, row.title.clone()))
            .child(detail);
        let mut item = kit::Row::new(
            ElementId::Name(SharedString::from(format!("session-row-{id}"))),
            name,
        )
        .height(Density::Glance.control() + S)
        .grows()
        .selected(row.selected)
        .unsaved(row.unsaved)
        .child(content);
        if !locked {
            item = item.on_click(cx.listener(move |root, _, _, cx| {
                root.app.sessions.gv_choose(id);
                cx.notify();
            }));
        }
        // A row's height follows its wrapped title, at least a Glance target.
        div()
            .w_full()
            .child(item)
            .when(locked, |row| row.opacity(0.5))
            .into_any_element()
    });
    let elements = elements.collect();
    let key = kit::PlaceKey::new("session-list", root.app.campaigns.active_id());
    kit::kept_column(
        &mut root.pages.lists,
        &key,
        gpui::px(2.0),
        elements,
        |at| rows.get(at).map(|row| kit::RowKey::of(&row.id)),
        window,
    )
}

trait SmallText {
    fn ty_small(self) -> Self;
}

impl SmallText for gpui::Div {
    fn ty_small(self) -> Self {
        use theme::TypeExt;
        self.ty(Type::Small)
    }
}
