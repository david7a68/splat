//! The design system. Read `docs/design-system.md`. Tokens are the only source of
//! colour, type and size. Screens compose `components` and never style by hand.
pub mod acts;
mod comparison;
pub mod components;
pub mod fact;
pub mod fitting;
pub mod icons;
pub mod layout;
pub mod list_place;
pub mod memo;
pub mod outcome;
pub mod reader;
pub mod removal;
pub mod resolved;
pub mod results;
pub mod save;
pub mod save_row;
pub mod status;
pub mod text_draft;
pub mod tokens;
pub mod turn_heading;

#[cfg(test)]
mod lint;

pub use acts::Acts;
pub use comparison::{Aligned, aligned};
pub use components::*;
#[allow(unused_imports)]
pub use layout::{
    ACTION_GAP, BackTo, CreateReasons, DraftOwner, EditorHead, EditorKind, MAX_WORD_CHARS,
    TitlePlacement, Unsaved, Word, first_unsaved, title_lead_in, title_placement,
};
pub use results::Results;
pub use save::Save;
pub use save_row::{CHANGED_ON_DISK, DraftState, NO_CHANGES};
pub use splat_campaign::and_list;
pub use status::StatusKind;
pub use tokens::*;
