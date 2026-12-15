//! What a run holds back of the monthly limit for chats in flight.
use super::fits;

#[test]
fn chats_in_flight_hold_back_their_estimate_until_they_are_done() {
    // Unlimited, anything fits.
    assert!(fits(None, u64::MAX / 2, 0, 1));
    // Two chats of 400 in flight under a limit of 1000 with 100 spent: a
    // third of 400 would pass it, one of 100 still fits.
    assert!(!fits(Some(1_000), 100, 800, 400));
    assert!(fits(Some(1_000), 100, 800, 100));
    // Once one finished and its reservation is released, the third fits.
    assert!(fits(Some(1_000), 500, 400, 100));
}
