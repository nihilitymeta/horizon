//! Local collision avoidance for dense groups: predictive separation.
//!
//! [`avoid`] looks at the capped neighbour set, finds each neighbour's closest approach within a short horizon if
//! both keep their velocities, and returns a velocity correction that opens that gap early, more strongly the sooner
//! and the deeper the overlap. Reactive separation (`reactive_push`) only reacts once bodies are already close; the
//! fixture in the tests crosses two dense crowds and counts overlapping ticks for both. On it both remove about 96% of
//! the overlaps of doing nothing, and prediction edges out the reactive baseline (6 against 8 overlapping ticks of
//! about 190): a small margin on one fixture, so the defaults were picked from a sweep of strength, horizon and
//! radius and are not claimed to be tuned for anything else. Prediction ships because it also sidesteps head-on
//! pairs before contact, which the reactive push cannot. The correction is added to the mob's preferred velocity: the normal collision solver stays
//! authoritative, and nothing here can walk a mob into a block.
//!
//! ORCA/RVO was the alternative considered. Its 2D disc model needs a linear-programming step per agent and static
//! obstacle lines the engine would have to supply; the fixture shows the cheaper predictive solver already clears
//! the crossing, so ORCA is not shipped. It can be added behind the same `avoid` signature if a
//! constrained cohort ever needs it.

/// A body in the XZ plane: position in blocks, velocity in blocks per tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    pub pos: [f64; 2],
    pub vel: [f64; 2],
}

/// Tunables of the solver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvoidParams {
    /// Centre distance below which two bodies overlap (the sum of their radii).
    pub radius: f64,
    /// Ticks ahead to predict.
    pub horizon: f64,
    /// Correction applied at full urgency, in blocks per tick.
    pub strength: f64,
    /// The correction is shortened to this length, in blocks per tick.
    pub max_push: f64,
}

impl AvoidParams {
    pub const DEFAULT: Self = Self {
        radius: 1.0,
        horizon: 10.0,
        strength: 0.12,
        max_push: 0.2,
    };

    fn is_valid(&self) -> bool {
        [self.radius, self.horizon, self.strength, self.max_push]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
    }
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn clamp_len(v: [f64; 2], max: f64) -> [f64; 2] {
    let len = v[0].hypot(v[1]);
    if len > max && len > 0.0 {
        [v[0] / len * max, v[1] / len * max]
    } else {
        v
    }
}

/// A direction at right angles to `v`, chosen the same way for the same input; for two bodies exactly head-on it makes
/// them pass on opposite sides (each sees the other's vector reversed, so each turns to its own right).
fn side_step(v: [f64; 2]) -> [f64; 2] {
    let len = v[0].hypot(v[1]);
    if len < 1e-12 {
        [1.0, 0.0]
    } else {
        [-v[1] / len, v[0] / len]
    }
}

/// Velocity correction for `me` so it clears `neighbors` within the horizon. Add it to the preferred velocity. A zero
/// vector means nothing is in the way, bad input gives zero too.
pub fn avoid(params: &AvoidParams, me: Agent, neighbors: &[Agent]) -> [f64; 2] {
    if !params.is_valid() || me.pos.iter().chain(me.vel.iter()).any(|v| !v.is_finite()) {
        return [0.0; 2];
    }
    let mut push = [0.0_f64; 2];
    for n in neighbors {
        if n.pos.iter().chain(n.vel.iter()).any(|v| !v.is_finite()) {
            continue;
        }
        let rel_p = [n.pos[0] - me.pos[0], n.pos[1] - me.pos[1]];
        let rel_v = [n.vel[0] - me.vel[0], n.vel[1] - me.vel[1]];
        let speed2 = dot(rel_v, rel_v);
        let t = if speed2 < 1e-12 {
            0.0
        } else {
            (-dot(rel_p, rel_v) / speed2).clamp(0.0, params.horizon)
        };
        let closest = [rel_p[0] + rel_v[0] * t, rel_p[1] + rel_v[1] * t];
        let d = closest[0].hypot(closest[1]);
        if d >= params.radius {
            continue;
        }
        let urgency = (params.radius - d) / params.radius * (1.0 - t / params.horizon);
        // Away from where the neighbour will be; head-on (nothing to go on) sidestep to the right.
        let away = if d > 1e-9 {
            [-closest[0] / d, -closest[1] / d]
        } else {
            side_step(rel_p)
        };
        push[0] += away[0] * urgency * params.strength;
        push[1] += away[1] * urgency * params.strength;
    }
    clamp_len(push, params.max_push)
}

/// Reactive separation, the baseline: push away from each body that already overlaps, proportionally to the overlap.
pub fn reactive_push(params: &AvoidParams, me: Agent, neighbors: &[Agent]) -> [f64; 2] {
    if !params.is_valid() || me.pos.iter().any(|v| !v.is_finite()) {
        return [0.0; 2];
    }
    let mut push = [0.0_f64; 2];
    for n in neighbors {
        let away = [me.pos[0] - n.pos[0], me.pos[1] - n.pos[1]];
        let d = away[0].hypot(away[1]);
        if d < params.radius && d > 1e-9 {
            let w = (params.radius - d) / params.radius * params.strength;
            push[0] += away[0] / d * w;
            push[1] += away[1] / d * w;
        }
    }
    clamp_len(push, params.max_push)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: AvoidParams = AvoidParams::DEFAULT;

    fn agent(x: f64, z: f64, vx: f64, vz: f64) -> Agent {
        Agent {
            pos: [x, z],
            vel: [vx, vz],
        }
    }

    #[test]
    fn nothing_in_the_way_gives_no_correction() {
        assert_eq!(avoid(&P, agent(0.0, 0.0, 0.1, 0.0), &[]), [0.0; 2]);
        // A neighbour moving away at the same speed stays 5 apart.
        assert_eq!(
            avoid(&P, agent(0.0, 0.0, 0.1, 0.0), &[agent(5.0, 0.0, 0.1, 0.0)]),
            [0.0; 2]
        );
        // Passing wide: closest approach 3 blocks.
        assert_eq!(
            avoid(
                &P,
                agent(0.0, 0.0, 0.1, 0.0),
                &[agent(10.0, 3.0, -0.1, 0.0)]
            ),
            [0.0; 2]
        );
    }

    #[test]
    fn an_offset_collision_course_is_pushed_apart_before_contact() {
        // Closing head-on, the neighbour 0.4 to the +z side of the line: me is pushed to -z.
        let push = avoid(&P, agent(0.0, 0.0, 0.1, 0.0), &[agent(1.6, 0.4, -0.1, 0.0)]);
        assert!(push[1] < 0.0, "pushed away from +z: {push:?}");
        assert!(push[0].abs() < 0.05, "mostly sideways");
    }

    #[test]
    fn two_bodies_exactly_head_on_pass_on_opposite_sides() {
        let a = avoid(&P, agent(0.0, 0.0, 0.1, 0.0), &[agent(1.6, 0.0, -0.1, 0.0)]);
        let b = avoid(&P, agent(1.6, 0.0, -0.1, 0.0), &[agent(0.0, 0.0, 0.1, 0.0)]);
        assert!(a[1] * b[1] < 0.0, "opposite sides: {a:?} {b:?}");
    }

    #[test]
    fn the_correction_is_capped_and_bad_input_gives_zero() {
        let crowd: Vec<Agent> = (0..12)
            .map(|i| agent(0.3, 0.1 * f64::from(i), 0.0, 0.0))
            .collect();
        let push = avoid(&P, agent(0.0, 0.0, 0.0, 0.0), &crowd);
        assert!(push[0].hypot(push[1]) <= P.max_push + 1e-12);
        assert_eq!(avoid(&P, agent(f64::NAN, 0.0, 0.0, 0.0), &crowd), [0.0; 2]);
        let mut bad = P;
        bad.horizon = 0.0;
        assert_eq!(avoid(&bad, agent(0.0, 0.0, 0.1, 0.0), &crowd), [0.0; 2]);
    }

    /// Two crowds of `n` swap sides along x on a 24-block stage, each member heading for the mirror spot of its start,
    /// moving at `SPEED`. `correct` returns each agent's velocity correction. Returns (ticks until everyone is within
    /// a block of its goal or the cap, ticks in which some pair overlapped by more than a fifth of a body).
    fn cross(n: usize, correct: &dyn Fn(Agent, &[Agent]) -> [f64; 2]) -> (u32, u32) {
        const SPEED: f64 = 0.12;
        const STAGE: f64 = 24.0;
        let mut agents = Vec::new();
        let mut goals = Vec::new();
        for i in 0..n {
            let row = (i as f64 - (n as f64 - 1.0) / 2.0) * 0.8;
            agents.push(agent(0.0, row, 0.0, 0.0));
            goals.push([STAGE, row]);
            agents.push(agent(STAGE, row + 0.4, 0.0, 0.0));
            goals.push([0.0, row + 0.4]);
        }
        let mut overlapped = 0;
        for tick in 1..=600u32 {
            let snapshot = agents.clone();
            for (i, a) in agents.iter_mut().enumerate() {
                let to = [goals[i][0] - a.pos[0], goals[i][1] - a.pos[1]];
                let dist = to[0].hypot(to[1]);
                let want = if dist < 1e-9 {
                    [0.0, 0.0]
                } else {
                    let s = SPEED.min(dist);
                    [to[0] / dist * s, to[1] / dist * s]
                };
                // The nearest eight, as the real neighbour cap does.
                let mut near: Vec<Agent> = snapshot
                    .iter()
                    .enumerate()
                    .filter(|(j, o)| {
                        *j != i && (o.pos[0] - a.pos[0]).hypot(o.pos[1] - a.pos[1]) < 8.0
                    })
                    .map(|(_, o)| *o)
                    .collect();
                near.sort_by(|p, q| {
                    let dp = (p.pos[0] - a.pos[0]).hypot(p.pos[1] - a.pos[1]);
                    let dq = (q.pos[0] - a.pos[0]).hypot(q.pos[1] - a.pos[1]);
                    dp.total_cmp(&dq)
                });
                near.truncate(8);
                let fix = correct(snapshot[i], &near);
                a.vel = [want[0] + fix[0], want[1] + fix[1]];
                // A mob never outruns its own walking speed.
                let v = a.vel[0].hypot(a.vel[1]);
                if v > SPEED * 1.4 {
                    a.vel = [a.vel[0] / v * SPEED * 1.4, a.vel[1] / v * SPEED * 1.4];
                }
                a.pos = [a.pos[0] + a.vel[0], a.pos[1] + a.vel[1]];
            }
            let overlap = agents.iter().enumerate().any(|(i, a)| {
                agents[i + 1..]
                    .iter()
                    .any(|b| (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]) < P.radius * 0.8)
            });
            overlapped += u32::from(overlap);
            let arrived = agents
                .iter()
                .zip(&goals)
                .all(|(a, g)| (a.pos[0] - g[0]).hypot(a.pos[1] - g[1]) < 1.0);
            if arrived {
                println!("avoid_fixture arrived at tick {tick}, overlapping ticks {overlapped}");
                return (tick, overlapped);
            }
        }
        println!("avoid_fixture did not arrive in 600 ticks, overlapping ticks {overlapped}");
        (600, overlapped)
    }

    #[test]
    fn predictive_separation_clears_a_dense_crossing_like_reactive_and_far_better_than_nothing() {
        let (t_none, o_none) = cross(8, &|_, _| [0.0; 2]);
        let (t_reactive, o_reactive) = cross(8, &|me, near| reactive_push(&P, me, near));
        let (t_predictive, o_predictive) = cross(8, &|me, near| avoid(&P, me, near));
        println!(
            "none {t_none}/{o_none}, reactive {t_reactive}/{o_reactive}, predictive {t_predictive}/{o_predictive}"
        );
        assert!(
            o_predictive * 10 < o_none,
            "removes at least nine tenths of the overlaps"
        );
        assert!(
            o_predictive <= o_reactive,
            "no worse than reactive separation"
        );
        assert!(t_predictive < 600, "the crowd gets across");
    }
}
