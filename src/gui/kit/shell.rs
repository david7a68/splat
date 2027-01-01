//! Controls that coordinate desktop pages, and the reusable widgets they compose.
pub use splat_gui_kit::gui::kit::*;

pub mod acts;
pub mod note_editor;
pub mod npc_card;
pub(crate) mod rich_paste;
pub(crate) mod undo_key;
pub mod world_type;

pub use acts::{SaveBar, acts};

pub use note_editor::{
    Attached, EditAnswer, Made, MadeFile, MadeKind, MadeStep, NewImage, NewNote, NoteEditor,
    NoteHandle, NoteKey, NoteLink, NoteLinks, NoteRead,
};

// These tests need the desktop harness. Keep the same gui::kit paths for gui-test.
#[cfg(test)]
pub mod field {
    pub use splat_gui_kit::gui::kit::field::*;
    mod tests;
}

#[cfg(test)]
pub mod link {
    pub use splat_gui_kit::gui::kit::link::*;
    mod tests;
}

#[cfg(test)]
#[path = "pager/tests.rs"]
mod pager;

#[cfg(test)]
pub mod panes {
    pub use splat_gui_kit::gui::kit::panes::*;
    mod tests;
}

#[cfg(test)]
pub mod probe {
    pub use splat_gui_kit::gui::kit::probe::*;

    pub mod layout {
        pub use splat_gui_kit::gui::kit::probe::layout::*;
        mod tests;
    }
}

#[cfg(test)]
pub mod results {
    pub use splat_gui_kit::gui::kit::results::*;
    mod tests;
}

#[cfg(test)]
pub mod scroll {
    pub use splat_gui_kit::gui::kit::scroll::*;
    mod tests;
}

#[cfg(test)]
pub mod stepper {
    pub use splat_gui_kit::gui::kit::stepper::*;
    mod tests;
}

#[cfg(test)]
pub mod tooltip {
    pub use splat_gui_kit::gui::kit::tooltip::*;
    mod tests;
}

#[cfg(test)]
pub mod virtual_list {
    pub use splat_gui_kit::gui::kit::virtual_list::*;
    mod tests;
}
