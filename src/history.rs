/// Back and Forward through what a reader opened. Library and Lookup each keep their own
/// trail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Back,
    Forward,
}

/// One reader's history: the places Back and Forward go to, oldest first. The open entry
/// is not in it. It sits between `steps[at - 1]`, where Back goes, and `steps[at]`, where
/// Forward goes. A step swaps the open entry with the one it goes to.
#[derive(Debug)]
pub struct Trail<T> {
    steps: Vec<T>,
    at: usize,
}

impl<T> Default for Trail<T> {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            at: 0,
        }
    }
}

impl<T> Trail<T> {
    /// Leave the open entry for a new one: Back returns to it, and nothing is ahead.
    pub fn leave(&mut self, here: Option<T>) {
        self.steps.truncate(self.at);
        self.steps.extend(here);
        self.at = self.steps.len();
    }

    /// Keep only the places `keep` keeps, in one pass; the open entry stays between the same
    /// neighbours.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let mut at = 0;
        let mut kept = 0;
        self.steps.retain(|place| {
            let stays = keep(place);
            if at < self.at && stays {
                kept += 1;
            }
            at += 1;
            stays
        });
        self.at = kept;
    }

    /// At most `max` places: the oldest leave first.
    pub fn keep_last(&mut self, max: usize) {
        let over = self.steps.len().saturating_sub(max);
        if over > 0 {
            self.steps.drain(..over);
            self.at = self.at.saturating_sub(over);
        }
    }

    /// The places a step goes through, nearest first.
    pub fn ahead(&self, step: Step) -> Box<dyn Iterator<Item = &T> + '_> {
        match step {
            Step::Back => Box::new(self.steps[..self.at].iter().rev()),
            Step::Forward => Box::new(self.steps[self.at..].iter()),
        }
    }

    /// Where a step would go.
    pub fn peek(&self, step: Step) -> Option<&T> {
        match step {
            Step::Back => self.steps.get(self.at.checked_sub(1)?),
            Step::Forward => self.steps.get(self.at),
        }
    }

    /// Take a step, if `find` finds where it goes. The open entry, `here`, takes its place.
    /// A place that is gone, or a step with no open entry to leave, drops that place.
    pub fn go<R>(
        &mut self,
        step: Step,
        here: Option<T>,
        find: impl FnOnce(&T) -> Option<R>,
    ) -> Option<(T, R)> {
        let slot = match step {
            Step::Back => self.at.checked_sub(1)?,
            Step::Forward => self.at,
        };
        let Some(found) = find(self.steps.get(slot)?) else {
            self.steps.remove(slot);
            self.at = slot;
            return None;
        };
        let target = match here {
            Some(here) => {
                self.at = slot + usize::from(step == Step::Forward);
                std::mem::replace(&mut self.steps[slot], here)
            }
            None => {
                self.at = slot;
                self.steps.remove(slot)
            }
        };
        Some((target, found))
    }
}
