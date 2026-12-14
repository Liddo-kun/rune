//! Tandem-owned (not in upstream Rune): the process-wide hold count behind Android keep-awake.

use super::Holds;

#[test]
fn first_take_and_last_give_cross_zero() {
    let mut holds = Holds::default();
    assert_eq!(holds.take(), Some(true));
    assert_eq!(holds.take(), None);
    assert_eq!(holds.give(), None);
    assert_eq!(holds.give(), Some(false));
}

#[test]
fn a_give_without_a_hold_is_ignored() {
    let mut holds = Holds::default();
    assert_eq!(holds.give(), None);
    assert_eq!(holds.take(), Some(true));
    assert_eq!(holds.give(), Some(false));
    assert_eq!(holds.give(), None);
}

#[test]
fn taking_again_after_the_last_give_is_a_first_take() {
    let mut holds = Holds::default();
    assert_eq!(holds.take(), Some(true));
    assert_eq!(holds.give(), Some(false));
    assert_eq!(holds.take(), Some(true));
}
