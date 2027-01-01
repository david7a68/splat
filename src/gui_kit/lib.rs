//! Window-local controls and document rendering shared by the desktop views.
#[cfg(test)]
use splat_content::content;
#[cfg(test)]
use splat_content_ui::persistence;
use splat_content_ui::{
    art, history, library, lookup, markdown_view, matching, requests, roll_table, rolls, world,
};
use splat_design::{design, state_context};

#[path = "../gui/widgets.rs"]
pub mod gui;
