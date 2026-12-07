//! The one owner check: an object that belongs to one campaign acts only through [`Owned`], and
//! only [`owned`] makes one. This module holds nothing else, so no other code in `world` (an
//! Undo, a save) can make the proof by hand: its fields are private to this module.
use crate::persistence::Campaign;
use uuid::Uuid;

/// An object that belongs to one campaign: a change, a rename, a tick, a draft. It acts (its
/// Undo, its save) only while that campaign is open, and only after [`owned`], the one check.
pub trait OfCampaign {
    /// Why it does not act while another campaign is open, in the DM's words.
    const REFUSED: &'static str;
    /// The campaign whose folder holds its note.
    fn campaign(&self) -> Uuid;
}

/// Proof that an object's campaign is the open one. Only [`owned`] makes one, so work that
/// takes it (the Undo of a change or a rename) cannot act in another campaign's folder:
///
/// ```compile_fail
/// use splat_content_ui::{persistence::Campaign, world::{Change, Owned}};
/// fn by_hand<'a>(change: &'a Change, open: &'a Campaign) -> Owned<'a, 'a, Change> {
///     Owned { object: change, campaign: open } // <- a proof made by hand
/// }
/// ```
///
/// Its twin, through the check, compiles:
///
/// ```
/// use splat_content_ui::{persistence::Campaign, world::{Change, Owned, owned}};
/// fn checked<'a>(change: &'a Change, open: &'a Campaign) -> Result<Owned<'a, 'a, Change>, String> {
///     owned(change, open)
/// }
/// ```
pub struct Owned<'a, 'c, T> {
    object: &'a T,
    campaign: &'c Campaign,
}

impl<'a, 'c, T> Owned<'a, 'c, T> {
    /// The object, whose campaign is the open one.
    pub fn object(&self) -> &'a T {
        self.object
    }

    /// The open campaign, which is the object's.
    pub fn campaign(&self) -> &'c Campaign {
        self.campaign
    }
}

/// `object`, while its campaign is `open`; else its refusal, before anything is read or written.
pub fn owned<'a, 'c, T: OfCampaign>(
    object: &'a T,
    open: &'c Campaign,
) -> Result<Owned<'a, 'c, T>, String> {
    if object.campaign() == open.id {
        Ok(Owned {
            object,
            campaign: open,
        })
    } else {
        Err(T::REFUSED.to_owned())
    }
}
