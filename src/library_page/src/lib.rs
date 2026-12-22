//! Library browsing and authoring.
extern crate self as splat;
use splat_content::content;
#[cfg(feature = "test-support")]
use splat_content_ui::requests;
use splat_content_ui::{
    campaigns, content_workspace, design, link_rename, lookup, matching, persistence, world,
};
use splat_design::state_context;

#[path = "../../library.rs"]
pub mod library;
