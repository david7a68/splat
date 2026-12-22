//! The design system (`docs/design-system.md`): tokens, and the words and states of its parts.
pub mod acts;
mod comparison;
pub mod components;
pub mod fact;
pub mod icons;
pub mod layout;
pub mod list_place;
pub mod memo;
pub mod outcome;
pub mod reader;
pub mod resolved;
pub mod results;
pub mod save;
pub mod save_row;
pub mod text_draft;
pub mod tokens;
pub mod turn_heading;

#[cfg(test)]
mod lint;

pub use acts::Acts;
pub use comparison::{Aligned, aligned};
pub use components::*;
pub use layout::{ACTION_GAP, TitlePlacement, Unsaved, title_lead_in, title_placement};
pub use results::Results;
pub use save::{CHANGED_ON_DISK, NO_CHANGES, Save, SaveWord, discarded_draft};
pub use save_row::DraftState;
pub use splat_campaign::and_list;
pub use tokens::*;
