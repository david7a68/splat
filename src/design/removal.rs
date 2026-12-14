//! An ordinary reversible removal acts at once. A decision needs a concrete reason
//! and belongs to one opening, even if the same object is shown again.
use super::memo::Revision;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Question(Revision);

pub struct Review<T, R> {
    pub target: T,
    pub reason: R,
    pub question: Question,
}

pub struct Removal<T, R>(Option<Review<T, R>>);

impl<T, R> Default for Removal<T, R> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T, R> Removal<T, R> {
    /// Return the target now or hold it until the DM answers this question.
    pub fn request(&mut self, target: T, reason: Option<R>) -> Option<T> {
        let Some(reason) = reason else {
            self.0 = None;
            return Some(target);
        };
        self.0 = Some(Review {
            target,
            reason,
            question: Question(Revision::next()),
        });
        None
    }

    pub fn review(&self) -> Option<&Review<T, R>> {
        self.0.as_ref()
    }

    /// Confirmation takes the target. Cancellation drops it.
    pub fn answer(&mut self, shown: Question) -> Option<T> {
        self.0
            .take_if(|review| review.question == shown)
            .map(|review| review.target)
    }
}
