//! Words made from other words by replacing parts of them, with what each part replaced: a byte
//! of the words made is taken back to the byte of the words it was made from (`Splices::back`).
//! Read's steps (comments out, embeds marked, the plan compacted, links written, empty sections
//! out) each record theirs, so a line of Read's words knows the note's byte it came from: the
//! place is carried by each step, never found again by comparing text.
use std::ops::Range;

/// One part replaced: bytes `from` of the input became bytes `made` of the output.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    from: Range<usize>,
    made: Range<usize>,
}

/// The parts one step replaced, in order. Bytes between them are copied as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Splices(Vec<Part>);

impl Splices {
    /// The input byte that output byte `at` came from: inside a replaced part, the part's
    /// first input byte; else the copied byte. O(log parts).
    pub fn back(&self, at: usize) -> usize {
        let next = self.0.partition_point(|part| part.made.start <= at);
        let Some(part) = next.checked_sub(1).and_then(|last| self.0.get(last)) else {
            return at;
        };
        if at < part.made.end {
            part.from.start
        } else {
            part.from.end + (at - part.made.end)
        }
    }

    /// Output byte `at` taken back through each of `steps`, the last step first.
    pub fn back_through(steps: &[&Splices], at: usize) -> usize {
        steps.iter().rev().fold(at, |at, step| step.back(at))
    }

    /// The splices of a step that replaced each of `parts` (input bytes, in order, apart) with
    /// as many output bytes as given.
    pub fn of(parts: impl IntoIterator<Item = (Range<usize>, usize)>) -> Self {
        let mut grown = 0_isize;
        Self(
            parts
                .into_iter()
                .map(|(from, len)| {
                    let start = from.start.saturating_add_signed(grown);
                    grown += len as isize - from.len() as isize;
                    Part {
                        from,
                        made: start..start + len,
                    }
                })
                .collect(),
        )
    }
}

/// Words being made from `input`: what is not replaced is copied, in order.
pub struct Splicer<'a> {
    input: &'a str,
    out: String,
    at: usize,
    parts: Vec<Part>,
}

impl<'a> Splicer<'a> {
    pub fn new(input: &'a str) -> Self {
        Self {
            input,
            out: String::with_capacity(input.len()),
            at: 0,
            parts: Vec::new(),
        }
    }

    /// Copy the input up to `from`, then put `words` in place of the input's bytes `from`.
    /// Each `from` starts at or after the end of the one before.
    pub fn replace(&mut self, from: Range<usize>, words: &str) {
        self.out.push_str(&self.input[self.at..from.start]);
        let start = self.out.len();
        self.out.push_str(words);
        self.parts.push(Part {
            from: from.clone(),
            made: start..self.out.len(),
        });
        self.at = from.end;
    }

    /// The words made, the rest of the input copied, and their splices.
    pub fn finish(mut self) -> (String, Splices) {
        self.out.push_str(&self.input[self.at..]);
        (self.out, Splices(self.parts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_goes_back_to_the_byte_it_came_from() {
        let input = "ab%%c%%de\nfg";
        let mut made = Splicer::new(input);
        made.replace(2..7, "");
        made.replace(10..10, ">");
        let (out, splices) = made.finish();
        assert_eq!(out, "abde\n>fg");
        let back: Vec<usize> = (0..out.len()).map(|at| splices.back(at)).collect();
        assert_eq!(back, [0, 1, 7, 8, 9, 10, 10, 11]);
        assert_eq!(Splices::of([(2..7, 0), (10..10, 1)]), splices);
        // A part replaced by other words: its bytes go back to the part's first byte.
        let mut linked = Splicer::new("ab[[c]]d");
        linked.replace(2..7, "C");
        let (made, links) = linked.finish();
        assert_eq!(made, "abCd");
        let back: Vec<usize> = (0..made.len()).map(|at| links.back(at)).collect();
        assert_eq!(back, [0, 1, 2, 7]);
        // Through two steps.
        let second = Splices::of([(0..2, 0)]);
        assert_eq!(Splices::back_through(&[&splices, &second], 0), 7);
    }
}
