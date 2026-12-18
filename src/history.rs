//! Back and Forward through what a reader opened. Library and Lookup each keep their own
//! trail.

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
        self.retain_mut(|place| keep(place));
    }

    pub fn retain_mut(&mut self, mut keep: impl FnMut(&mut T) -> bool) {
        let mut at = 0;
        let mut kept = 0;
        self.steps.retain_mut(|place| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::VecDeque;

    #[derive(Clone, Copy, Debug)]
    enum Command {
        Leave(Option<u8>),
        Go(Step, Option<u8>, Option<u8>),
        RetainExcept(u8),
        Limit(usize),
    }

    #[derive(Default)]
    struct History {
        past: VecDeque<u8>,
        future: VecDeque<u8>,
    }

    impl History {
        fn go(&mut self, step: Step, here: Option<u8>, missing: Option<u8>) -> Option<u8> {
            let target = match step {
                Step::Back => self.past.pop_back(),
                Step::Forward => self.future.pop_front(),
            }?;
            if Some(target) == missing {
                return None;
            }
            if let Some(here) = here {
                match step {
                    Step::Back => self.future.push_front(here),
                    Step::Forward => self.past.push_back(here),
                }
            }
            Some(target)
        }

        fn limit(&mut self, max: usize) {
            while self.past.len() + self.future.len() > max {
                let _ = self.past.pop_front().or_else(|| self.future.pop_front());
            }
        }
    }

    fn check_walk(commands: &[Command]) {
        use Command::*;
        let mut trail = Trail::default();
        let mut expected = History::default();
        for (at, &command) in commands.iter().enumerate() {
            let walked = &commands[..=at];
            match command {
                Leave(here) => {
                    expected.future.clear();
                    expected.past.extend(here);
                    trail.leave(here);
                }
                Go(step, here, missing) => {
                    let actual = trail
                        .go(step, here, |&place| (Some(place) != missing).then_some(()))
                        .map(|(place, ())| place);
                    assert_eq!(actual, expected.go(step, here, missing), "{walked:?}");
                }
                RetainExcept(place) => {
                    expected.past.retain(|&past| past != place);
                    expected.future.retain(|&future| future != place);
                    trail.retain(|&kept| kept != place);
                }
                Limit(max) => {
                    expected.limit(max);
                    trail.keep_last(max);
                }
            }
            let past: Vec<_> = expected.past.iter().rev().copied().collect();
            let future: Vec<_> = expected.future.iter().copied().collect();
            for (step, places) in [(Step::Back, past), (Step::Forward, future)] {
                assert_eq!(trail.peek(step), places.first(), "{step:?}: {walked:?}");
                assert_eq!(
                    trail.ahead(step).copied().collect::<Vec<_>>(),
                    places,
                    "{step:?}: {walked:?}"
                );
            }
        }
    }

    #[test]
    fn history_examples_match_two_queues() {
        use Command::*;
        let leave = |place| Leave(Some(place));
        let back = |here| Go(Step::Back, Some(here), None);
        let forward = |here| Go(Step::Forward, Some(here), None);

        check_walk(&[
            leave(1),
            leave(2),
            back(3),
            back(2),
            back(1),
            forward(1),
            forward(2),
            forward(3),
        ]);
        check_walk(&[leave(1), leave(2), back(3), leave(2), back(4), back(2)]);
        check_walk(&[
            leave(1),
            leave(0),
            leave(2),
            leave(3),
            back(4),
            RetainExcept(0),
            Limit(2),
        ]);
        check_walk(&[
            leave(1),
            leave(0),
            Go(Step::Back, Some(2), Some(0)),
            back(2),
            forward(1),
            Go(Step::Back, None, None),
        ]);
        // A small limit can remove the nearest forward entry too.
        check_walk(&[
            leave(1),
            leave(2),
            leave(3),
            back(4),
            back(3),
            back(2),
            Limit(1),
            forward(1),
        ]);
    }

    fn command() -> impl Strategy<Value = Command> {
        use Command::*;
        let place = || 0_u8..5;
        let optional_place = || proptest::option::of(place());
        prop_oneof![
            3 => optional_place().prop_map(Leave),
            5 => (any::<bool>(), optional_place(), optional_place()).prop_map(
                |(back, here, missing)| Go(if back { Step::Back } else { Step::Forward }, here, missing)
            ),
            1 => place().prop_map(RetainExcept),
            1 => (0_usize..6).prop_map(Limit),
        ]
    }

    proptest! {
        #[test]
        fn generated_history_matches_two_queues(commands in proptest::collection::vec(command(), 1..40)) {
            check_walk(&commands);
        }
    }
}
