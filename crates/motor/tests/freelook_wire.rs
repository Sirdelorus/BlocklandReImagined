//! The wire bound a client's free-look head turn stays within: the
//! wrapped half-circle a strafe driver's third-person look runs through,
//! where the clamped turns on foot and in the seat stop at
//! `MAX_FREELOOK`.
use bri_motor::player::MoveInput;

/// v20's `maxFreelookAngle`, which every clamped turn stops at.
const MAX_FREELOOK: f32 = bri_motor::player::MAX_FREELOOK;

#[test]
fn the_head_turn_rides_the_wrapped_half_circle() {
    let input = |head_yaw: f32| MoveInput {
        head_yaw,
        ..Default::default()
    };
    // The clamped turn, on foot and in the seat alike.
    assert!(input(MAX_FREELOOK).validate().is_ok());
    // A strafe driver's third-person free look wraps through the whole
    // circle: past the clamp, to the back of the head, and the exact
    // bound ride.
    assert!(input(3.1).validate().is_ok());
    assert!(input(-std::f32::consts::PI).validate().is_ok());
    assert!(input(std::f32::consts::PI).validate().is_ok());
    // Past the wrapped range is refused, as the clamp used to refuse it.
    assert!(input(std::f32::consts::PI + 0.1).validate().is_err());
    assert!(input(f32::NAN).validate().is_err());
    assert!(input(f32::INFINITY).validate().is_err());
}
