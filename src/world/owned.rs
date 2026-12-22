//! The one owner check: an object that belongs to one campaign acts only through [`Owned`], and
use crate::persistence::Campaign;
use uuid::Uuid;

pub trait OfCampaign {
    const REFUSED: &'static str;
    fn campaign(&self) -> Uuid;
}

pub struct Owned<'a, 'c, T> {
    object: &'a T,
    campaign: &'c Campaign,
}

impl<'a, 'c, T> Owned<'a, 'c, T> {
    pub fn object(&self) -> &'a T {
        self.object
    }

    pub fn campaign(&self) -> &'c Campaign {
        self.campaign
    }
}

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
