//! `body_rotation_tick` by a type's `body_rotation`: a standing cow (`getMaxHeadYRot` 75)
//! whose head the look control turned. Expected values are worked out by hand from
//! `BodyRotationControl.clientTick` and from the modes' rules.
use super::*;
use horizon_core::geometry::Vec3;
use std::sync::Arc;

fn standing(mode: BodyRotationMode, head: f32) -> Mob {
    let mut kind = (*crate::mobs::sensor_scan_tests::kind()).clone();
    kind.max_head_y_rot = 75.0;
    kind.flags.body_rotation = mode;
    let mut m = Mob::new(1, Arc::new(kind), Vec3::ZERO, 0.0);
    m.previous = m.position;
    m.body_yaw = 0.0;
    m.head_yaw = head;
    m
}

/// Ticks `m` once per entry of `heads` (the head the look control set that tick)
/// and returns the body yaw after each.
fn bodies(m: &mut Mob, heads: &[f32]) -> Vec<f32> {
    heads
        .iter()
        .map(|&head| {
            m.head_yaw = head;
            m.body_rotation_tick();
            m.body_yaw
        })
        .collect()
}

fn assert_close(got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len());
    for (tick, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(
            (g - w).abs() < 1.0e-4,
            "tick {}: body {g}, want {w}\n{got:?}",
            tick + 1
        );
    }
}

/// Vanilla's ramp, unchanged: a 60 degree glance resets the stable time and leaves the body
/// (within 75); ticks 2 to 11 wait; from tick 12 the allowance shrinks 7.5 a tick (67.5,
/// 60, 52.5, ... 0), so the body starts moving on tick 14 and reaches the head on tick 21.
#[test]
fn vanilla_follows_the_head_after_ten_ticks_over_ten_ticks() {
    let mut m = standing(BodyRotationMode::Vanilla, 0.0);
    let got = bodies(&mut m, &[60.0; 22]);
    let mut want = vec![0.0; 13];
    want.extend([7.5, 15.0, 22.5, 30.0, 37.5, 45.0, 52.5, 60.0, 60.0]);
    assert_close(&got, &want);
}

/// `smooth`: the body turns toward the head at the set rate, either way, and stops on it.
#[test]
fn smooth_turns_a_standing_body_at_its_rate_both_ways() {
    let smooth = BodyRotationMode::Smooth {
        degrees_per_tick: 5.0,
    };
    let mut m = standing(smooth, 0.0);
    assert_close(
        &bodies(&mut m, &[22.0; 6]),
        &[5.0, 10.0, 15.0, 20.0, 22.0, 22.0],
    );
    assert_close(
        &bodies(&mut m, &[-8.0; 8]),
        &[17.0, 12.0, 7.0, 2.0, -3.0, -8.0, -8.0, -8.0],
    );
    // A head beyond `getMaxHeadYRot` is first held to 75 from the body, which then turns
    // toward it at the same rate.
    let mut m = standing(smooth, 0.0);
    assert_close(&bodies(&mut m, &[120.0]), &[5.0]);
    assert!((m.head_yaw - 75.0).abs() < 1.0e-4, "head {}", m.head_yaw);
}

/// `frozen`: a standing body never follows the head, which stays within 75 of it.
#[test]
fn frozen_holds_a_standing_body() {
    let mut m = standing(BodyRotationMode::Frozen, 0.0);
    assert_close(&bodies(&mut m, &[60.0; 30]), &[0.0; 30]);
    assert_close(&bodies(&mut m, &[-120.0]), &[0.0]);
    assert!((m.head_yaw + 75.0).abs() < 1.0e-4, "head {}", m.head_yaw);
}

/// `BodyRotationControl.clientTick`: a standing mob whose head is turned 40 degrees squares
/// its body up behind it, unless a mob rides it (`notCarryingMobPassengers`): then the body
/// stays put however long it stands, and walking turns it again.
#[test]
fn a_standing_vehicle_with_a_mob_passenger_keeps_its_body() {
    let stand = |mob_passenger: bool| {
        let mut kind = (*crate::mobs::sensor_scan_tests::kind()).clone();
        kind.species = Species::Spider;
        kind.max_head_y_rot = 75.0;
        let mut m = Mob::new(1, Arc::new(kind), Vec3::ZERO, 0.0);
        m.ai.body.mob_passenger = mob_passenger;
        m.body_yaw = 0.0;
        m.head_yaw = 40.0;
        for _ in 0..30 {
            m.previous = m.position;
            m.body_rotation_tick();
        }
        m
    };
    let free = stand(false);
    assert!(
        free.body_yaw > 30.0,
        "a free mob's body turned only to {}",
        free.body_yaw
    );
    let mut held = stand(true);
    assert_eq!(
        held.body_yaw, 0.0,
        "the vehicle's body turned after its head"
    );
    // Moving: yBodyRot = getYRot whoever rides.
    held.yaw = 90.0;
    held.previous = held.position;
    held.position.x += 1.0;
    held.body_rotation_tick();
    assert_eq!(held.body_yaw, 90.0);
}
