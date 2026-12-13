#[path = "../src/design/fitting.rs"]
mod fitting;

#[kani::proof]
#[kani::unwind(6)]
fn measure_each_legal_candidate_once_until_the_first_fit() {
    let legal: [bool; 5] = kani::any();
    let fits: [Option<u8>; 5] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= 5);
    let mut measured = [0; 5];
    let mut count = 0;
    let chosen = fitting::first_fit(
        0..n,
        |i| legal[i],
        |i| {
            measured[count] = i;
            count += 1;
            fits[i]
        },
    );
    let first = (0..n).find(|&i| legal[i] && fits[i].is_some());
    assert_eq!(chosen, first.map(|i| (i, fits[i].unwrap())));
    let end = first.map_or(n, |i| i + 1);
    assert!(
        measured[..count]
            .iter()
            .copied()
            .eq((0..end).filter(|&i| legal[i]))
    );
}
