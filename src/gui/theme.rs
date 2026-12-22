//! Splat's tokens (`design::tokens`, `docs/design-system.md`) as GPUI values. Pages and kit parts
//! take every colour, size and font from here.
use crate::design::tokens;
use gpui::{App, FontStyle, FontWeight, Hsla, Pixels, Rgba, SharedString, Styled, TextAlign, px};
use std::{borrow::Cow, sync::LazyLock};

/// The design palette, with the translucent layers that only the renderer uses.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    palette: crate::design::Colors<Hsla>,
    pub backdrop: Hsla,
    pub shadow: Hsla,
    pub selection: Hsla,
    /// A find's match behind its words, and the current match's.
    pub found: Hsla,
    pub found_current: Hsla,
}

impl std::ops::Deref for Colors {
    type Target = crate::design::Colors<Hsla>;

    fn deref(&self) -> &Self::Target {
        &self.palette
    }
}

pub fn color(token: crate::design::Color) -> Hsla {
    let [r, g, b, a] =
        [token.r(), token.g(), token.b(), token.a()].map(|part| f32::from(part) / 255.0);
    Rgba { r, g, b, a }.into()
}

pub fn colors() -> &'static Colors {
    static DARK: LazyLock<Colors> = LazyLock::new(|| {
        let palette = crate::design::colors().map(color);
        Colors {
            palette,
            backdrop: gpui::black().alpha(120.0 / 255.0),
            shadow: gpui::black().alpha(110.0 / 255.0),
            selection: palette.accent.alpha(0.28),
            found: palette.result.warning.alpha(0.22),
            found_current: palette.result.warning.alpha(0.5),
        }
    });
    &DARK
}

/// A size per design token, under the token's own name.
macro_rules! token_sizes {
    ($($name:ident),* $(,)?) => {
        $(pub const $name: Pixels = px(tokens::$name);)*
    };
}

token_sizes! {
    XS, S, M, L, XL, XXL, ICON_SLOT, RADIUS_CONTROL, RADIUS_LAYER, HAIRLINE_WIDTH, FOCUS_WIDTH,
    MIN_TARGET, RAIL_WIDTH, RAIL_WIDE_WIDTH, RAIL_WIDE_FROM, RAIL_DRAG_MAX_WIDTH, PANEL_MIN_WIDTH,
    PANEL_MAX_WIDTH, PANEL_DRAG_MAX_WIDTH, RUN_LIST_KEEPS, PANEL_LEAVES_PAGE, RAIL_LEAVES_WINDOW,
    READER_MEASURE, FORM_WIDTH, LIST_MEASURE,
}

/// The accent bar of a selected navigation item and of a message's tone.
pub const MARK_WIDTH: Pixels = px(3.0);
/// The underline of a chosen segment.
pub const UNDERLINE_WIDTH: Pixels = px(2.0);
pub const SCROLL_BAR_WIDTH: Pixels = px(8.0);
/// The gap between items in a column.
pub const LINE_GAP: Pixels = px(6.0);
pub const RAIL_ITEM_GAP: Pixels = px(2.0);
pub const SPLITTER_WIDTH: Pixels = px(10.0);
pub const TOOLTIP_WIDTH: Pixels = px(320.0);
/// A dialog's distance from the window's top and sides.
pub const DIALOG_INSET: Pixels = XXL;
/// A button's default height and every one-line text field's.
pub const CONTROL_HEIGHT: Pixels = Density::Scan.control();

/// How dense a control is, by what it is for (`tokens::Density`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Density {
    Glance,
    Scan,
    Read,
}

impl Density {
    const fn token(self) -> tokens::Density {
        match self {
            Self::Glance => tokens::Density::Glance,
            Self::Scan => tokens::Density::Scan,
            Self::Read => tokens::Density::Read,
        }
    }

    pub const fn control(self) -> Pixels {
        px(self.token().control())
    }

    pub const fn row(self) -> Pixels {
        px(self.token().row())
    }
}

pub use crate::design::Type;
pub use tokens::{RUN_COMPACT, RUN_LARGE, RUN_REGULAR, RunScale};

/// The font families Splat ships (`assets/fonts/`).
pub mod family {
    pub const UI: &str = "IBM Plex Sans";
    pub const SERIF: &str = "Source Serif 4";
    pub const SERIF_TITLE: &str = "Source Serif 4 Subhead";
    pub const SERIF_SMALL: &str = "Source Serif 4 SmText";
    pub const MONO: &str = "Hack";
    pub const ICONS: &str = crate::gui::icons::FAMILY;
}

/// The fallbacks every font has: Source Serif 4 for symbols such as `× – ½`, then Phosphor.
pub fn fallbacks() -> gpui::FontFallbacks {
    static ORDER: LazyLock<gpui::FontFallbacks> = LazyLock::new(|| {
        gpui::FontFallbacks::from_fonts(vec![family::SERIF.to_owned(), family::ICONS.to_owned()])
    });
    ORDER.clone()
}

/// The one way Splat makes a font, so measured text is shaped as the drawn text.
pub fn font(family: &'static str, weight: FontWeight, style: FontStyle) -> gpui::Font {
    gpui::Font {
        family: SharedString::new_static(family),
        features: gpui::FontFeatures::default(),
        fallbacks: Some(fallbacks()),
        weight,
        style,
    }
}

/// The design role as GPUI measures and fonts.
pub trait TypeFace: Sized {
    fn role(self) -> Type;

    fn size_px(self) -> Pixels {
        px(self.role().size())
    }

    fn line_px(self) -> Pixels {
        px(self.role().line())
    }

    fn face(self) -> (&'static str, FontWeight) {
        let role = self.role();
        match role.family() {
            _ if role == Type::Mono => (family::MONO, FontWeight::NORMAL),
            tokens::FAMILY_UI_MEDIUM => (family::UI, FontWeight::MEDIUM),
            tokens::FAMILY_UI_BOLD => (family::UI, FontWeight::BOLD),
            tokens::FAMILY_SERIF_TITLE => (family::SERIF_TITLE, FontWeight::SEMIBOLD),
            tokens::FAMILY_SERIF_SEMIBOLD => (family::SERIF, FontWeight::SEMIBOLD),
            tokens::FAMILY_SERIF_SMALL_STRONG => (family::SERIF_SMALL, FontWeight::SEMIBOLD),
            tokens::FAMILY_SERIF_SMALL => (family::SERIF_SMALL, FontWeight::NORMAL),
            tokens::FAMILY_SERIF | tokens::FAMILY_SERIF_ITALIC => {
                (family::SERIF, FontWeight::NORMAL)
            }
            _ => (family::UI, FontWeight::NORMAL),
        }
    }

    fn family_name(self) -> &'static str {
        self.face().0
    }

    fn weight(self) -> FontWeight {
        self.face().1
    }

    fn style(self) -> FontStyle {
        match self.role() {
            Type::ProseItalic => FontStyle::Italic,
            _ => FontStyle::Normal,
        }
    }

    fn font(self) -> gpui::Font {
        let role = self.role();
        self::font(role.family_name(), role.weight(), role.style())
    }

    fn icons() -> gpui::Font {
        self::font(family::ICONS, FontWeight::NORMAL, FontStyle::Normal)
    }

    /// `Label` is set in capitals, with tracking (`kit::text` draws both).
    fn capitals(self) -> bool {
        self.role() == Type::Label
    }
}

impl TypeFace for Type {
    fn role(self) -> Type {
        self
    }
}

/// Text styles on any GPUI element.
pub trait TypeExt: Styled + Sized {
    /// Set this element's text in a role of the type ramp, with the fallbacks.
    fn ty(self, ty: Type) -> Self {
        self.font(ty.font())
            .text_size(ty.size_px())
            .line_height(ty.line_px())
    }

    /// Icon glyphs (`gui::icons`) at a role's size and line.
    fn icon_font(self, ty: Type) -> Self {
        self.font(Type::icons())
            .text_size(ty.size_px())
            .line_height(ty.line_px())
    }

    fn number_align(mut self) -> Self {
        self.text_style().text_align = Some(TextAlign::Right);
        self
    }
}

impl<T: Styled> TypeExt for T {}

/// The theme of the parts that Splat uses from gpui-component. Splat's fonts load first, because
/// gpui-component resolves its default fonts as it starts.
pub fn install(cx: &mut App) {
    let fonts = splat_assets::FONTS.iter().map(|(_, bytes)| *bytes);
    let fonts = fonts.chain([splat_assets::PHOSPHOR, splat_assets::MONO]);
    if let Err(error) = cx
        .text_system()
        .add_fonts(fonts.map(Cow::Borrowed).collect())
    {
        eprintln!("Splat could not load its fonts: {error}");
    }
    gpui_component::init(cx);
    use gpui_component::{Theme, ThemeMode};
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        let k = colors();
        let t = &mut theme.colors;
        t.background = k.page;
        t.foreground = k.text;
        t.border = k.field_border;
        t.input = k.field_border;
        t.ring = k.focus;
        t.caret = k.focus;
        t.selection = k.selection;
        t.muted = k.raised;
        t.muted_foreground = k.faint;
        t.accent = k.hover;
        t.accent_foreground = k.text;
        t.primary = k.accent_fill;
        t.primary_foreground = k.on_accent;
        t.secondary = k.raised;
        t.secondary_foreground = k.text;
        t.danger = k.destructive;
        t.warning = k.result.warning;
        t.success = k.result.success;
        t.info = k.result.info;
        t.link = k.accent;
        t.link_hover = k.accent_hover;
        t.link_active = k.accent;
        t.popover = k.raised;
        t.popover_foreground = k.text;
        t.scrollbar = k.page;
        t.scrollbar_thumb = k.field_border;
        t.scrollbar_thumb_hover = k.faint;
        theme.font_family = SharedString::new_static(family::UI);
        theme.font_size = Type::Body.size_px();
        theme.mono_font_family = SharedString::new_static(family::MONO);
        theme.mono_font_size = Type::Mono.size_px();
        theme.radius = RADIUS_CONTROL;
        theme.radius_lg = RADIUS_LAYER;
        theme.shadow = true;
        theme.focus_ring = true;
        theme.scrollbar_mode = gpui_component::scroll::ScrollbarMode::Always;
        theme.cursor_blink = gpui_base::input::CursorBlink::steady();
    });
    // The bar keeps to its lane (`kit::scroll`) and does not grow. `Theme::update` rebuilds the
    // base theme, so this comes last.
    let base = gpui_base::Theme::global_mut(cx);
    let track = |style: gpui_base::ScrollbarTrackStyle| style.width(SCROLL_BAR_WIDTH);
    let thumb =
        |style: gpui_base::ScrollbarThumbStyle| style.width(SCROLL_BAR_WIDTH).inset(px(0.0));
    let styles = base.scrollbar.styles().clone();
    base.scrollbar = gpui_base::ScrollbarTheme::new()
        .with_mode(base.scrollbar.mode())
        .with_motion(base.scrollbar.motion())
        .with_styles(
            styles
                .track(track)
                .track_hover(track)
                .track_active(track)
                .thumb(thumb)
                .thumb_hover(thumb)
                .thumb_active(thumb),
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(name: &str, gpui: Hsla, token: crate::design::Color) {
        let rgba = gpui.to_rgb();
        let channels = [rgba.r, rgba.g, rgba.b].map(|v| (v * 255.0).round() as i32);
        let expected = [token.r(), token.g(), token.b()].map(i32::from);
        let close = channels
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= 1);
        assert!(close, "{name}: {channels:?} != {expected:?}");
    }

    /// Every role's font, the icon font and the style an element gets from them carry the
    /// fallbacks in their order: Source Serif 4 for symbols, then Phosphor. The check reads the
    /// fonts asked for, not the fonts this machine has.
    #[test]
    fn every_font_has_the_fallbacks_in_order() {
        let order = Some(gpui::FontFallbacks::from_fonts(vec![
            "Source Serif 4".to_owned(),
            crate::gui::icons::FAMILY.to_owned(),
        ]));
        for ty in Type::ALL {
            assert_eq!(ty.font().fallbacks, order, "{ty:?}");
            let mut styled = gpui::div().ty(ty);
            assert_eq!(styled.text_style().font_fallbacks, order, "{ty:?} by `ty`");
            assert_eq!(
                styled.text_style().font_family.as_deref(),
                Some(ty.family_name()),
                "{ty:?} by `ty`"
            );
            let mut icons = gpui::div().icon_font(ty);
            assert_eq!(icons.text_style().font_fallbacks, order, "icons at {ty:?}");
        }
        assert_eq!(Type::icons().fallbacks, order, "the icon font");
    }

    /// The GPUI theme and the design tokens are one design: the colours arrive whole. (The sizes
    /// read their tokens; the design lint's `theme-copies-token` finds a copy.)
    #[test]
    fn the_gpui_theme_is_the_design_tokens() {
        let (g, e) = (colors(), tokens::colors());
        for (name, a, b) in [
            ("page", g.page, e.page),
            ("rail", g.rail, e.rail),
            ("raised", g.raised, e.raised),
            ("well", g.well, e.well),
            ("hover", g.hover, e.hover),
            ("raised_hover", g.raised_hover, e.raised_hover),
            ("selected", g.selected, e.selected),
            ("selected_mark", g.selected_mark, e.selected_mark),
            ("current_row", g.current_row, e.current_row),
            ("hairline", g.hairline, e.hairline),
            ("rule", g.rule, e.rule),
            ("field_border", g.field_border, e.field_border),
            ("text", g.text, e.text),
            ("muted", g.muted, e.muted),
            ("faint", g.faint, e.faint),
            ("disabled", g.disabled, e.disabled),
            ("accent", g.accent, e.accent),
            ("stat_heading", g.stat_heading, e.stat_heading),
            ("accent_fill", g.accent_fill, e.accent_fill),
            ("on_accent", g.on_accent, e.on_accent),
            ("focus", g.focus, e.focus),
            ("destructive", g.destructive, e.destructive),
            ("hp.bloodied", g.hp.bloodied, e.hp.bloodied),
            ("hp.temp", g.hp.temp, e.hp.temp),
            ("side.enemies", g.side.enemies, e.side.enemies),
            ("sync.conflict", g.sync.conflict, e.sync.conflict),
            ("document.unsaved", g.document.unsaved, e.document.unsaved),
            ("result.error", g.result.error, e.result.error),
            ("result.warning", g.result.warning, e.result.warning),
            ("result.success", g.result.success, e.result.success),
            (
                "participant.concentrating",
                g.participant.concentrating,
                e.participant.concentrating,
            ),
        ] {
            same(name, a, b);
        }
    }
}
