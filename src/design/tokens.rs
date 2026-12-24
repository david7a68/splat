//! Design tokens: every colour, text size, space and shape of the app.

/// 0xRRGGBB. `gui::theme::color` turns it into a colour that paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

/// The roles of a palette, here in tokens and in `gui::theme` in the renderer’s colours.
macro_rules! palette {
    (roles { $($role:ident),+ } families { $($field:ident: $family:ident { $($member:ident),+ }),+ }) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub struct $family<C = Color> {
                $(pub $member: C),+
            }
        )+

        #[derive(Clone, Copy, Debug)]
        pub struct Colors<C = Color> {
            $(pub $role: C,)+
            $(pub $field: $family<C>),+
        }

        impl<C> Colors<C> {
            pub fn map<T>(self, convert: impl Fn(C) -> T) -> Colors<T> {
                Colors {
                    $($role: convert(self.$role),)+
                    $($field: $family {
                        $($member: convert(self.$field.$member)),+
                    }),+
                }
            }

            #[cfg(test)]
            fn named(self) -> Vec<(&'static str, C)> {
                vec![
                    $((stringify!($role), self.$role),)+
                    $($((
                        concat!(stringify!($field), ".", stringify!($member)),
                        self.$field.$member,
                    )),+),+
                ]
            }
        }
    };
}

palette! {
    roles {
        page, rail, raised, well, hover, raised_hover, selected, selected_mark, current_row,
        hairline, rule, field_border, text, muted, faint, disabled, accent, stat_heading,
        accent_fill, accent_hover, on_accent, focus, destructive, recording
    }
    families {
        turn: Turn { current, next },
        hp: Hp { healthy, damaged, bloodied, zero, temp, unknown, track },
        participant: Participant { absent, concentrating, condition, changed },
        side: Side { party, enemies, other },
        sync: Sync { off, first_read, matching, pending, conflict, read_only, error },
        connection: Connection { connected, offline, busy },
        document: Document { clean, unsaved, saved, invalid, external, read_only },
        result: ResultTones { error, warning, success, info },
        roll: Roll { best }
    }
}

const GREEN: Color = Color(0x93BF97);
const SAND: Color = Color(0xD9BC74);
const ROSE: Color = Color(0xF29BC4);
const RED: Color = Color(0xF4898A);
const MUTED: Color = Color(0xBDB3A3);
const FAINT: Color = Color(0x9D9384);
const TEXT: Color = Color(0xE9E1D3);

pub const DARK: Colors = Colors {
    page: Color(0x1B1815),
    rail: Color(0x151210),
    raised: Color(0x25211C),
    well: Color(0x120F0D),
    hover: Color(0x29241F),
    raised_hover: Color(0x302A25),
    selected: Color(0x322C27),
    selected_mark: MUTED,
    current_row: Color(0x343D55),
    hairline: Color(0x342E28),
    rule: Color(0x4A4238),
    field_border: Color(0x7A6E5F),
    text: TEXT,
    muted: MUTED,
    faint: FAINT,
    disabled: Color(0x8A7F70),
    accent: Color(0xA9BDE6),
    stat_heading: Color(0xE2BD89),
    accent_fill: Color(0x8FA6D4),
    accent_hover: Color(0xA9BDE6),
    on_accent: Color(0x14110E),
    focus: Color(0xC9D6F2),
    destructive: RED,
    recording: RED,
    turn: Turn {
        current: Color(0xA9BDE6),
        next: MUTED,
    },
    hp: Hp {
        healthy: Color(0x8FB08A),
        damaged: TEXT,
        bloodied: Color(0xEBA176),
        zero: RED,
        temp: Color(0x86C5C0),
        unknown: FAINT,
        track: Color(0x3D362E),
    },
    participant: Participant {
        absent: FAINT,
        concentrating: Color(0x7CCBEA),
        condition: Color(0xDCCBA9),
        changed: MUTED,
    },
    side: Side {
        party: Color(0xCFC6B4),
        enemies: Color(0xFA8F55),
        other: Color(0xB8A9D4),
    },
    sync: Sync {
        off: FAINT,
        first_read: MUTED,
        matching: GREEN,
        pending: SAND,
        conflict: ROSE,
        read_only: MUTED,
        error: RED,
    },
    connection: Connection {
        connected: GREEN,
        offline: FAINT,
        busy: MUTED,
    },
    document: Document {
        clean: FAINT,
        unsaved: SAND,
        saved: GREEN,
        invalid: RED,
        external: SAND,
        read_only: MUTED,
    },
    result: ResultTones {
        error: RED,
        warning: SAND,
        success: GREEN,
        info: MUTED,
    },
    roll: Roll { best: SAND },
};

pub fn colors() -> &'static Colors {
    &DARK
}

// The 4 px grid.
pub const XS: f32 = 4.0;
pub const S: f32 = 8.0;
pub const M: f32 = 12.0;
pub const L: f32 = 16.0;
pub const XL: f32 = 24.0;
pub const XXL: f32 = 32.0;

/// The room an icon takes before an action's words: the Body-size glyph, its `XS` gap and 2 px.
pub const ICON_SLOT: f32 = Type::Body.size() + XS + 2.0;
/// The minimum size of every target (WCAG 2.5.8).
pub const MIN_TARGET: f32 = 24.0;

/// The die of a natural 20 or a natural 1.
pub const DIE: f32 = 24.0;

pub const RADIUS_CONTROL: f32 = 3.0;
pub const RADIUS_LAYER: f32 = 6.0;
pub const HAIRLINE_WIDTH: f32 = 1.0;
pub const FOCUS_WIDTH: f32 = 2.0;

pub const RAIL_WIDTH: f32 = 136.0;
/// Past this window width the rail can afford a campaign's whole name.
pub const RAIL_WIDE_WIDTH: f32 = 188.0;
pub const RAIL_WIDE_FROM: f32 = 1400.0;
/// A drag can take the rail this far, in a window with room for it.
pub const RAIL_DRAG_MAX_WIDTH: f32 = 320.0;
pub const PANEL_MIN_WIDTH: f32 = 340.0;
pub const PANEL_MAX_WIDTH: f32 = 560.0;
/// A drag can take a side panel past the width it has by itself.
pub const PANEL_DRAG_MAX_WIDTH: f32 = 720.0;
/// A roster and its dock need this much beside a panel. With less, their words are cut.
pub const RUN_LIST_KEEPS: f32 = 454.0;
/// The same for Lookup and Notes, which sit outside the page's margins.
pub const PANEL_LEAVES_PAGE: f32 = RUN_LIST_KEEPS + 2.0 * M;
/// The rail is first, so it cannot see a panel. This leaves room for the page and one.
pub const RAIL_LEAVES_WINDOW: f32 = PANEL_LEAVES_PAGE + PANEL_MIN_WIDTH;
pub const READER_MEASURE: f32 = 488.0;
/// The prose of a note that the DM writes: about 85 characters.
pub const NOTE_MEASURE: f32 = 640.0;
pub const FORM_WIDTH: f32 = 560.0;
/// A list keeps its actions near the names on wide windows.
pub const LIST_MEASURE: f32 = 880.0;

/// How much the words of a wide DM screen tile grow. The DM reads them from a distance.
pub const PROSE_LARGE: f32 = 1.125;

/// Control and row sizes. A level belongs to a screen, not to the app.
#[derive(Clone, Copy, PartialEq)]
pub enum Density {
    Glance,
    Scan,
    Read,
}
impl Density {
    pub const fn control(self) -> f32 {
        match self {
            Self::Glance => 36.0,
            Self::Scan => 30.0,
            Self::Read => 28.0,
        }
    }
    pub const fn row(self) -> f32 {
        match self {
            Self::Glance => 36.0,
            Self::Scan => 32.0,
            Self::Read => 28.0,
        }
    }
}

const _: () = assert!(Density::Read.control() >= MIN_TARGET && Density::Read.row() >= MIN_TARGET);

/// The type sizes of the live run and of the DM screen's Party tile. They grow with the room of a
/// row: the DM reads both from a distance.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RunScale {
    pub row: f32,
    pub name: f32,
    pub hp: f32,
    pub hp_max: f32,
    pub stat: f32,
    pub condition: f32,
    pub mark: f32,
    /// The widest a roster row should be at this size, so a name stays near its HP.
    pub max_width: f32,
}

/// The party bar, and a Party tile with little room.
pub const PARTY_SMALL: RunScale = RunScale {
    row: 32.0,
    name: 12.0,
    hp: 14.0,
    hp_max: 12.0,
    stat: 12.0,
    condition: 12.0,
    mark: 12.0,
    max_width: 480.0,
};
/// The rows close up before a player leaves the tile.
pub const PARTY_TIGHT: RunScale = RunScale {
    row: 26.0,
    ..PARTY_SMALL
};
pub const RUN_COMPACT: RunScale = RunScale {
    row: 38.0,
    name: 16.0,
    hp: 20.0,
    hp_max: 13.0,
    stat: 15.0,
    condition: 14.0,
    mark: 12.0,
    max_width: 560.0,
};
pub const RUN_REGULAR: RunScale = RunScale {
    row: 52.0,
    name: 18.0,
    hp: 24.0,
    hp_max: 15.0,
    stat: 16.0,
    condition: 15.0,
    mark: 13.0,
    max_width: 640.0,
};
pub const RUN_LARGE: RunScale = RunScale {
    row: 68.0,
    name: 22.0,
    hp: 30.0,
    hp_max: 18.0,
    stat: 19.0,
    condition: 16.0,
    mark: 14.0,
    max_width: 760.0,
};

impl RunScale {
    /// The largest size at which every row still fits in this height and width.
    pub fn fit(height: f32, width: f32, rows: usize) -> Self {
        let each = height / rows.max(1) as f32;
        [RUN_LARGE, RUN_REGULAR]
            .into_iter()
            .find(|scale| each >= scale.row && width >= scale.max_width - 120.0)
            .unwrap_or(RUN_COMPACT)
    }
}

pub const FAMILY_UI: &str = "ui";
pub const FAMILY_UI_MEDIUM: &str = "ui-medium";
pub const FAMILY_UI_BOLD: &str = "ui-bold";
pub const FAMILY_SERIF: &str = "serif";
pub const FAMILY_SERIF_ITALIC: &str = "serif-italic";
pub const FAMILY_SERIF_SEMIBOLD: &str = "serif-semibold";
pub const FAMILY_SERIF_TITLE: &str = "serif-title";
pub const FAMILY_SERIF_SMALL: &str = "serif-small";
pub const FAMILY_SERIF_SMALL_STRONG: &str = "serif-small-strong";

macro_rules! type_scale {
    ($($role:ident => ($size:literal, $line:literal, $family:ident),)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Type { $($role),+ }

        impl Type {
            pub const fn size(self) -> f32 {
                match self { $(Self::$role => $size),+ }
            }

            pub const fn line(self) -> f32 {
                match self { $(Self::$role => $line),+ }
            }

            pub const fn family(self) -> &'static str {
                match self { $(Self::$role => $family),+ }
            }
        }
    };
}

type_scale! {
    Display => (26.0, 32.0, FAMILY_SERIF_TITLE),
    Title => (20.0, 26.0, FAMILY_SERIF_TITLE),
    Section => (17.0, 23.0, FAMILY_SERIF_TITLE),
    Heading => (14.0, 20.0, FAMILY_UI_MEDIUM),
    Body => (14.0, 20.0, FAMILY_UI),
    Strong => (14.0, 20.0, FAMILY_UI_MEDIUM),
    Name => (15.0, 20.0, FAMILY_UI_MEDIUM),
    Small => (12.0, 16.0, FAMILY_UI),
    Group => (12.0, 14.0, FAMILY_UI_MEDIUM),
    Label => (11.0, 14.0, FAMILY_UI_MEDIUM),
    Numeral => (14.0, 20.0, FAMILY_UI),
    NumeralLarge => (18.0, 22.0, FAMILY_UI_BOLD),
    Round => (18.0, 22.0, FAMILY_UI_BOLD),
    Prose => (16.0, 24.0, FAMILY_SERIF),
    ProseCompact => (15.0, 22.0, FAMILY_SERIF),
    ProseStrong => (16.0, 24.0, FAMILY_SERIF_SEMIBOLD),
    ProseItalic => (16.0, 24.0, FAMILY_SERIF_ITALIC),
    StatLabel => (13.0, 18.0, FAMILY_SERIF_SMALL_STRONG),
    Stat => (13.0, 18.0, FAMILY_SERIF_SMALL),
    Mono => (13.0, 18.0, FAMILY_UI),
}

/// The height of a Library entry row.
pub const ENTRY_ROW_HEIGHT: f32 = 44.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast of two colours.
    fn contrast(a: Color, b: Color) -> f32 {
        let light = [a, b].map(|Color(hex)| {
            let [_, r, g, b] = hex.to_be_bytes().map(|part| {
                let part = f32::from(part) / 255.0;
                match part <= 0.03928 {
                    true => part / 12.92,
                    false => ((part + 0.055) / 1.055).powf(2.4),
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        });
        light[0].max(light[1]) / light[0].min(light[1])
    }

    /// Every role is a text colour but these.
    const NO_TEXT: [&str; 19] = [
        "page",
        "rail",
        "raised",
        "well",
        "hover",
        "raised_hover",
        "selected",
        "selected_mark",
        "current_row",
        "hairline",
        "rule",
        "field_border",
        "disabled",
        "accent_fill",
        "accent_hover",
        "on_accent",
        "focus",
        "hp.healthy",
        "hp.track",
    ];

    #[test]
    fn text_is_readable_on_each_surface() {
        let c = colors();
        let surfaces = [
            c.page,
            c.rail,
            c.raised,
            c.well,
            c.hover,
            c.raised_hover,
            c.selected,
        ];
        for (name, color) in c.named() {
            if NO_TEXT.contains(&name) {
                continue;
            }
            // The current row is a stronger fill: it has muted text in place of faint.
            let current = (color != c.faint).then_some(c.current_row);
            for surface in surfaces.into_iter().chain(current) {
                let ratio = contrast(color, surface);
                assert!(ratio >= 4.5, "{name} on {surface:X?}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn states_and_controls_stand_apart() {
        let c = colors();
        for (name, a, b, least) in [
            ("hover", c.hover, c.page, 1.1),
            ("raised hover", c.raised_hover, c.raised, 1.1),
            ("selected on hover", c.selected, c.hover, 1.1),
            ("current row on selected", c.current_row, c.selected, 1.2),
            ("current row", c.current_row, c.page, 1.6),
            (
                "selected mark on selected",
                c.selected_mark,
                c.selected,
                3.0,
            ),
            ("selected mark on the rail", c.selected_mark, c.rail, 3.0),
            ("primary words", c.on_accent, c.accent_fill, 3.0),
            ("primary words, hover", c.on_accent, c.accent_hover, 3.0),
            ("primary fill", c.accent_fill, c.page, 3.0),
            ("field edge on the rail", c.field_border, c.rail, 3.0),
            ("field edge on raised", c.field_border, c.raised, 3.0),
            ("focus on raised", c.focus, c.raised, 3.0),
            ("focus on the current row", c.focus, c.current_row, 3.0),
            ("HP bar", c.hp.healthy, c.page, 3.0),
            ("disabled", c.disabled, c.page, 3.0),
        ] {
            let ratio = contrast(a, b);
            assert!(ratio >= least, "{name}: {ratio:.3}, below {least}");
        }
    }

    #[test]
    fn meanings_in_one_place_have_distinct_colours() {
        let c = colors();
        for (name, Color(a), Color(b)) in [
            (
                "party, concentrating",
                c.side.party,
                c.participant.concentrating,
            ),
            ("enemies, damaged", c.side.enemies, c.hp.damaged),
            ("bloodied, conflict", c.hp.bloodied, c.sync.conflict),
            ("enemies, conflict", c.side.enemies, c.sync.conflict),
            ("enemies, bloodied", c.side.enemies, c.hp.bloodied),
            ("enemies, error", c.side.enemies, c.result.error),
            ("side, condition", c.side.enemies, c.participant.condition),
            ("temp, healthy", c.hp.temp, c.hp.healthy),
            ("changed, conflict", c.participant.changed, c.sync.conflict),
            ("damaged, warning", c.hp.damaged, c.result.warning),
            ("selected mark, turn", c.selected_mark, c.turn.current),
            ("selected mark, focus", c.selected_mark, c.focus),
        ] {
            let parts = a.to_be_bytes().into_iter().zip(b.to_be_bytes());
            let apart: u32 = parts.map(|(a, b)| u32::from(a.abs_diff(b))).sum();
            assert!(apart >= 60, "{name}: {apart}");
        }
    }

    #[test]
    fn the_run_scale_grows_only_when_rows_fit() {
        for (height, width, rows, scale) in [
            (432.0, 450.0, 12, RUN_COMPACT),
            (432.0, 600.0, 8, RUN_REGULAR),
            (800.0, 760.0, 8, RUN_LARGE),
            (800.0, 760.0, 20, RUN_COMPACT),
        ] {
            assert_eq!(RunScale::fit(height, width, rows), scale);
        }
    }
}
