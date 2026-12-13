//! Seed the trail directly with numbered visits, leaving a gap for the open place.
//! The model marks each reachable visit. Those below `split` are behind the reader.
include!("../src/history.rs");

#[kani::proof]
#[kani::unwind(6)]
fn navigation_preserves_both_sides_of_the_open_place() {
    let n: usize = kani::any();
    let open: usize = kani::any();
    kani::assume(open <= n && n <= 4);
    let mut steps = vec![0, 1, 2, 3, 4];
    steps.remove(open);
    steps.truncate(n);
    let mut trail = if n == 0 {
        Trail::default()
    } else {
        Trail { steps, at: open }
    };
    let mut split = open;
    let mut visible = [true; 5];
    visible[open] = false;
    let here = kani::any::<bool>().then_some(open);
    match kani::any::<u8>() {
        0 => {
            trail.leave(here);
            split = n + 1;
            visible[open..].fill(false);
            visible[open] = here.is_some();
        }
        1 => {
            let keep: [bool; 5] = kani::any();
            let mut limit: usize = kani::any();
            trail.retain(|p| keep[*p]);
            trail.keep_last(limit);
            // Take the newest surviving visits first.
            for p in (0..=n).rev() {
                visible[p] &= keep[p] && limit > 0;
                limit -= usize::from(visible[p]);
            }
        }
        _ => {
            let (step, target) = if kani::any() {
                (Step::Back, open.checked_sub(1))
            } else {
                (Step::Forward, (open < n).then_some(open + 1))
            };
            let found: bool = kani::any();
            if let Some(p) = target {
                // The target leaves history whether it opens or has disappeared.
                visible[p] = false;
                split = p;
                visible[open] = found && here.is_some();
            }
            let moved = trail.go(step, here, |p| found.then_some(*p));
            assert_eq!(moved, target.filter(|_| found).map(|p| (p, p)));
        }
    }
    let backwards: bool = kani::any();
    let step = if backwards { Step::Back } else { Step::Forward };
    let mut ahead = trail.ahead(step);
    let mut nearest = None;
    for i in 0..=n {
        let p = if backwards { n - i } else { i };
        if visible[p] && (p < split) == backwards {
            nearest.get_or_insert(p);
            assert_eq!(ahead.next(), Some(&p));
        }
    }
    assert_eq!(ahead.next(), None);
    assert_eq!(trail.peek(step).copied(), nearest);
}
