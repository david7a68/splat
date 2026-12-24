//! Back and Forward through what a reader opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Back,
    Forward,
}

/// The open entry is not in `steps`: it sits between `steps[at - 1]`, where Back goes, and
/// `steps[at]`, where Forward goes. A step swaps it with the one it goes to.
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
    pub fn leave(&mut self, here: Option<T>) {
        self.steps.truncate(self.at);
        self.steps.extend(here);
        self.at = self.steps.len();
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.retain_mut(|place| keep(place));
    }

    pub fn retain_mut(&mut self, mut keep: impl FnMut(&mut T) -> bool) {
        let ahead = self.steps.split_off(self.at);
        self.steps.retain_mut(&mut keep);
        self.at = self.steps.len();
        let stay = |mut place| keep(&mut place).then_some(place);
        self.steps.extend(ahead.into_iter().filter_map(stay));
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.steps.iter_mut()
    }

    pub fn keep_last(&mut self, max: usize) {
        let over = self.steps.len().saturating_sub(max);
        self.steps.drain(..over);
        self.at = self.at.saturating_sub(over);
    }

    pub fn ahead(&self, step: Step) -> Box<dyn Iterator<Item = &T> + '_> {
        match step {
            Step::Back => Box::new(self.steps[..self.at].iter().rev()),
            Step::Forward => Box::new(self.steps[self.at..].iter()),
        }
    }

    pub fn peek(&self, step: Step) -> Option<&T> {
        self.ahead(step).next()
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trail_walks_back_and_forward() {
        let mut trail = Trail::default();
        for place in [1, 2, 3] {
            trail.leave(Some(place));
        }
        let go = |trail: &mut Trail<u8>, step, here, missing| {
            let found = trail.go(step, here, |&place| (place != missing).then_some(()));
            found.map(|(place, ())| place)
        };
        let ahead = |trail: &Trail<u8>| {
            [Step::Back, Step::Forward].map(|step| trail.ahead(step).copied().collect::<Vec<_>>())
        };
        assert_eq!(go(&mut trail, Step::Back, Some(4), 0), Some(3));
        assert_eq!(go(&mut trail, Step::Back, Some(3), 0), Some(2));
        assert_eq!(ahead(&trail), [vec![1], vec![3, 4]]);
        assert_eq!(go(&mut trail, Step::Forward, Some(2), 0), Some(3));
        assert_eq!(ahead(&trail), [vec![2, 1], vec![4]]);
        // A place that is gone leaves the trail, and the page stays.
        assert_eq!(go(&mut trail, Step::Back, Some(3), 2), None);
        assert_eq!(ahead(&trail), [vec![1], vec![4]]);
        assert_eq!(go(&mut trail, Step::Back, None, 0), Some(1));
        assert_eq!(ahead(&trail), [vec![], vec![4]]);
        trail.leave(Some(5));
        assert_eq!(ahead(&trail), [vec![5], vec![]], "a new place ends Forward");
        for place in [6, 7, 8] {
            trail.leave(Some(place));
        }
        trail.retain(|&place| place != 7);
        assert_eq!(go(&mut trail, Step::Back, Some(9), 0), Some(8));
        assert_eq!(ahead(&trail), [vec![6, 5], vec![9]]);
        trail.keep_last(2);
        assert_eq!(ahead(&trail), [vec![6], vec![9]], "the oldest goes first");
        assert_eq!(trail.peek(Step::Forward), Some(&9));
    }
}
