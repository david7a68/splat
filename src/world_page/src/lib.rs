//! The World page and its notes and repairs.
extern crate self as splat;
use splat_content::content;

use splat_content_ui::{
    content_workspace, design, library, lookup, matching, npc_generator, persistence, world,
};

#[cfg(test)]
use splat_character::character;

#[path = "../../world/page.rs"]
pub mod page;
