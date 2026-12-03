//! Herd steering: separation, alignment, cohesion and leader following, as one pure function.
//!
//! [`steer`] turns a mob's position, velocity and capped neighbour set into one preferred step in the XZ plane. It
//! never decides where a mob may walk: the caller turns the step into a navigation intent and the vanilla pathfinder
//! stays the judge of what is passable, so steering cannot make a blocked voxel traversable. All sums run in the
//! order the neighbours are given (nearest first, ties by id), in `f64`, with no RNG, so the result is reproducible.

use crate::group::Neighbor;

/// Weights and ranges of one group style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SteeringParams {
    /// Neighbours closer than this push the mob away.
    pub separation_radius: f64,
    pub separation_weight: f64,
    pub alignment_weight: f64,
    pub cohesion_weight: f64,
    /// Weight of the pull towards the follow point behind a leader.
    pub leader_weight: f64,
    /// How far behind the leader's heading a follower aims.
    pub leader_follow_distance: f64,
    /// The step is shortened to this length.
    pub max_step: f64,
    /// Steps shorter than this are ignored, so a settled herd stands still.
    pub dead_zone: f64,
}

impl SteeringParams {
    /// Mild defaults for grazing land animals: stay apart, drift together, follow a leader loosely.
    pub const GRAZING: Self = Self {
        separation_radius: 2.0,
        separation_weight: 1.5,
        alignment_weight: 0.3,
        cohesion_weight: 0.6,
        leader_weight: 1.0,
        leader_follow_distance: 3.0,
        max_step: 6.0,
        dead_zone: 0.75,
    };

    pub fn is_finite(&self) -> bool {
        [
            self.separation_radius,
            self.separation_weight,
            self.alignment_weight,
            self.cohesion_weight,
            self.leader_weight,
            self.leader_follow_distance,
            self.max_step,
            self.dead_zone,
        ]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0)
    }
}

/// What the mob knows about one neighbour: the query result plus its position and velocity from the same snapshot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NeighborState {
    pub neighbor: Neighbor,
    pub pos: [f64; 3],
    pub velocity: [f64; 3],
}

/// The group's leader, if the mob follows one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeaderState {
    pub pos: [f64; 3],
    pub velocity: [f64; 3],
}

/// The result of one steering evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Steering {
    /// Head for this point (the mob's own height; the pathfinder picks the real one).
    Go { target: [f64; 3] },
    /// Nothing worth moving for.
    Settled,
    /// No neighbour and no leader in range: the mob has left its herd and should fall back to its own behaviour.
    Detached,
}

fn len2(v: [f64; 2]) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// One preferred step for a mob at `pos` moving at `velocity`.
pub fn steer(
    params: &SteeringParams,
    pos: [f64; 3],
    velocity: [f64; 3],
    neighbors: &[NeighborState],
    leader: Option<LeaderState>,
) -> Steering {
    if !params.is_finite() || pos.iter().chain(velocity.iter()).any(|v| !v.is_finite()) {
        return Steering::Settled;
    }
    if neighbors.is_empty() && leader.is_none() {
        return Steering::Detached;
    }
    let mut total = [0.0_f64; 2];

    // Separation: push away from each close neighbour, harder the closer it is.
    for n in neighbors {
        let away = [pos[0] - n.pos[0], pos[2] - n.pos[2]];
        let d = len2(away);
        if d < params.separation_radius && d > 1e-9 {
            let push = (1.0 - d / params.separation_radius) * params.separation_weight;
            total[0] += away[0] / d * push * params.separation_radius;
            total[1] += away[1] / d * push * params.separation_radius;
        }
    }

    if !neighbors.is_empty() {
        let count = neighbors.len() as f64;
        // Alignment: match the neighbours' mean heading.
        let mut vel = [0.0_f64; 2];
        let mut centre = [0.0_f64; 2];
        for n in neighbors {
            vel[0] += n.velocity[0];
            vel[1] += n.velocity[2];
            centre[0] += n.pos[0];
            centre[1] += n.pos[2];
        }
        // Velocity is blocks per tick; scale it to a few seconds so the weight acts on a visible distance.
        total[0] += (vel[0] / count - velocity[0]) * params.alignment_weight * 20.0;
        total[1] += (vel[1] / count - velocity[2]) * params.alignment_weight * 20.0;
        // Cohesion: drift towards the centroid.
        total[0] += (centre[0] / count - pos[0]) * params.cohesion_weight;
        total[1] += (centre[1] / count - pos[2]) * params.cohesion_weight;
    }

    if let Some(leader) = leader {
        let heading = [leader.velocity[0], leader.velocity[2]];
        let h = len2(heading);
        let behind = if h > 1e-6 {
            [
                -heading[0] / h * params.leader_follow_distance,
                -heading[1] / h * params.leader_follow_distance,
            ]
        } else {
            [0.0, 0.0]
        };
        let spot = [leader.pos[0] + behind[0], leader.pos[2] + behind[1]];
        total[0] += (spot[0] - pos[0]) * params.leader_weight;
        total[1] += (spot[1] - pos[2]) * params.leader_weight;
    }

    let length = len2(total);
    if length < params.dead_zone {
        return Steering::Settled;
    }
    let scale = if length > params.max_step {
        params.max_step / length
    } else {
        1.0
    };
    Steering::Go {
        target: [pos[0] + total[0] * scale, pos[1], pos[2] + total[1] * scale],
    }
}

/// One step of splitmix64: a fixed, portable integer hash (no `std` hasher, whose output may change).
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A grazing spot for a calm herd member: a point within `radius` blocks of `anchor`, chosen from the entity id and a
/// per-entity `epoch` counter only. The same pair always gives the same spot, different ids or epochs give different
/// spots, and the spots are spread evenly over the disc, so members spread out while grazing without moving in step.
/// `anchor` is usually the herd's centroid. A non-finite anchor or radius returns the anchor unchanged.
pub fn drift_target(entity: u64, epoch: u64, anchor: [f64; 3], radius: f64) -> [f64; 3] {
    if !radius.is_finite() || radius <= 0.0 || anchor.iter().any(|v| !v.is_finite()) {
        return anchor;
    }
    let h = mix(entity.wrapping_mul(0xD6E8_FEB8_6659_FD93) ^ mix(epoch));
    let angle = (h & 0xFFFF) as f64 / 65536.0 * std::f64::consts::TAU;
    // The square root makes the spots uniform over the disc rather than bunched at the centre.
    let r = ((h >> 16) & 0xFFFF) as f64 / 65536.0;
    let r = r.sqrt() * radius;
    [
        anchor[0] + angle.cos() * r,
        anchor[1],
        anchor[2] + angle.sin() * r,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: u64, x: f64, z: f64, vx: f64, vz: f64) -> NeighborState {
        NeighborState {
            neighbor: Neighbor {
                entity: id,
                distance_sq: x * x + z * z,
            },
            pos: [x, 0.0, z],
            velocity: [vx, 0.0, vz],
        }
    }

    fn go(s: Steering) -> [f64; 3] {
        match s {
            Steering::Go { target } => target,
            other => panic!("expected Go, got {other:?}"),
        }
    }

    const P: SteeringParams = SteeringParams::GRAZING;

    #[test]
    fn a_lone_mob_is_detached() {
        assert_eq!(steer(&P, [0.0; 3], [0.0; 3], &[], None), Steering::Detached);
    }

    #[test]
    fn a_close_neighbour_pushes_away_along_the_line_between_them() {
        let t = go(steer(
            &P,
            [0.0; 3],
            [0.0; 3],
            &[n(1, 1.0, 0.0, 0.0, 0.0)],
            None,
        ));
        assert!(
            t[0] < 0.0,
            "pushed to -x, away from a neighbour at +x: {t:?}"
        );
        assert!(t[2].abs() < 1e-9);
    }

    #[test]
    fn a_far_neighbour_attracts_by_cohesion() {
        let t = go(steer(
            &P,
            [0.0; 3],
            [0.0; 3],
            &[n(1, 10.0, 0.0, 0.0, 0.0)],
            None,
        ));
        // Cohesion 0.6 * 10 = 6: right at the max step.
        assert!((t[0] - 6.0).abs() < 1e-9, "{t:?}");
    }

    #[test]
    fn a_settled_herd_stands_still() {
        // A neighbour 2 blocks away with the same velocity: no separation, little cohesion (1.2 > dead zone) ...
        let t = steer(
            &P,
            [0.0; 3],
            [0.0; 3],
            &[n(1, 1.0, 0.0, 0.0, 0.0), n(2, -1.0, 0.0, 0.0, 0.0)],
            None,
        );
        // ... but two neighbours either side cancel exactly.
        assert_eq!(t, Steering::Settled);
    }

    #[test]
    fn alignment_follows_the_neighbours_heading() {
        let mut params = P;
        params.cohesion_weight = 0.0;
        params.separation_weight = 0.0;
        let t = go(steer(
            &params,
            [0.0; 3],
            [0.0; 3],
            &[n(1, 5.0, 0.0, 0.0, 0.2)],
            None,
        ));
        assert!(t[2] > 0.0 && t[0].abs() < 1e-9, "{t:?}");
    }

    #[test]
    fn a_follower_aims_behind_a_moving_leader() {
        let mut params = P;
        params.cohesion_weight = 0.0;
        let leader = LeaderState {
            pos: [10.0, 0.0, 0.0],
            velocity: [0.2, 0.0, 0.0],
        };
        let t = go(steer(
            &params,
            [0.0; 3],
            [0.0; 3],
            &[n(1, 10.0, 0.0, 0.2, 0.0)],
            Some(leader),
        ));
        // Follow point is (10 - 3, 0); the step is capped at 6, so the target is at most x = 6 and moving +x.
        assert!(t[0] > 0.0 && t[0] <= 6.0 + 1e-9, "{t:?}");
        // A leader alone (no neighbours) still steers rather than detaches.
        assert!(matches!(
            steer(&params, [0.0; 3], [0.0; 3], &[], Some(leader)),
            Steering::Go { .. }
        ));
    }

    #[test]
    fn the_step_is_capped_and_bad_numbers_settle() {
        let t = go(steer(
            &P,
            [0.0; 3],
            [0.0; 3],
            &[n(1, 100.0, 0.0, 0.0, 0.0)],
            None,
        ));
        assert!((t[0] - 6.0).abs() < 1e-9);
        assert_eq!(
            steer(
                &P,
                [f64::NAN, 0.0, 0.0],
                [0.0; 3],
                &[n(1, 1.0, 0.0, 0.0, 0.0)],
                None
            ),
            Steering::Settled
        );
        let mut bad = P;
        bad.max_step = f64::NAN;
        assert_eq!(
            steer(&bad, [0.0; 3], [0.0; 3], &[n(1, 5.0, 0.0, 0.0, 0.0)], None),
            Steering::Settled
        );
    }

    #[test]
    fn the_same_inputs_give_the_same_target() {
        let ns = [n(1, 3.0, 1.0, 0.05, 0.0), n(2, -2.0, 4.0, 0.0, 0.02)];
        assert_eq!(
            steer(&P, [0.0; 3], [0.0; 3], &ns, None),
            steer(&P, [0.0; 3], [0.0; 3], &ns, None)
        );
    }

    #[test]
    fn a_grazing_spot_is_deterministic_bounded_and_varied() {
        let anchor = [100.0, 64.0, -50.0];
        assert_eq!(
            drift_target(7, 3, anchor, 6.0),
            drift_target(7, 3, anchor, 6.0)
        );
        let mut spots = Vec::new();
        for id in 0..8u64 {
            for epoch in 0..8u64 {
                let s = drift_target(id, epoch, anchor, 6.0);
                let d = ((s[0] - anchor[0]).powi(2) + (s[2] - anchor[2]).powi(2)).sqrt();
                assert!(d <= 6.0 + 1e-9, "inside the radius: {d}");
                assert_eq!(s[1], anchor[1]);
                spots.push(s);
            }
        }
        // 64 spots, none repeated, and they reach into every quadrant of the disc.
        for (i, a) in spots.iter().enumerate() {
            assert!(spots[i + 1..].iter().all(|b| a != b));
        }
        for (sx, sz) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            assert!(
                spots
                    .iter()
                    .any(|s| (s[0] - anchor[0]) * sx > 1.0 && (s[2] - anchor[2]) * sz > 1.0)
            );
        }
    }

    #[test]
    fn a_bad_radius_or_anchor_leaves_the_anchor() {
        let a = [1.0, 2.0, 3.0];
        assert_eq!(drift_target(1, 1, a, 0.0), a);
        assert_eq!(drift_target(1, 1, a, f64::NAN), a);
        assert_eq!(drift_target(1, 1, [f64::NAN, 0.0, 0.0], 5.0)[1], 0.0);
    }
}
