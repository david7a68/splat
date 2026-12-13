#[path = "../src/design/components/health.rs"]
mod health;
use health::{HpState, hp_state};

#[kani::proof]
fn zero_stands_alone_and_bloodied_includes_exactly_half() {
    let hp: Option<i64> = kani::any();
    let max: Option<i64> = kani::any();
    let state = hp_state(hp, max);
    let expected = if hp == Some(0) {
        HpState::Zero
    } else if let (Some(hp), Some(max)) = (hp, max) {
        if hp >= max {
            HpState::Healthy
        } else if max > 0 && 2 * i128::from(hp) <= i128::from(max) {
            HpState::Bloodied
        } else {
            HpState::Damaged
        }
    } else {
        HpState::Unknown
    };
    assert_eq!(state, expected);
}
