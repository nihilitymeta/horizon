//! Opt-in herd movement for grazing land animals (cows, sheep and wild horses). A tamed animal never joins a herd.
//!
//! `HerdMovement` is a goal that lets an adult follow its herd: it gathers the capped set of nearby adults of its
//! species, asks `horizon_navigation::steer` for a step and submits it as a navigation intent, which the vanilla
//! navigation serves. The pathfinder stays the judge of what can be walked, so a herd never steps where vanilla
//! would not.
//!
//! It is off by default and changes nothing then: `can_use` is false without drawing from any random. Turn it on with
//! `HORIZON_HERD_MOVEMENT=1` or [`set_enabled`]. The lowest-id adult of a herd is its leader and keeps vanilla's
//! behaviour; the others follow it and keep apart. A mob with no herd in range falls back to vanilla's goals.
//!
//! A settled follower also grazes: now and then (staggered by id) it wanders to a spot within a few blocks of the
//! herd's centre, so the herd spreads and regroups instead of standing in a knot.
//!
//! Left out for now: schooling fish, and a settings screen switch (the toggle belongs to the Horizon layer, which cannot call the engine).
use super::nav_intent::VanillaNavigation;
use crate::{
    AlarmParams, EvaluatorKind, GroupKey, LeaderState, MAX_NEIGHBOR_RADIUS, NavigationIntent,
    NavigationProfile, NavigationProfileId, NavigationService, NeighborGrid, NeighborState,
    ProfileRegistry, Steering, SteeringParams, drift_target, steer,
};
use horizon_client_lib::goal_clone;
use horizon_client_lib::mobs::goals::{Cx, Goal, MOVE};
use horizon_client_lib::mobs::{Mob, Seen};
use horizon_core::geometry::{Aabb, Vec3};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// 0 = not decided (read the environment), 1 = off, 2 = on.
static ENABLED: AtomicU8 = AtomicU8::new(0);

/// Whether herd movement is on.
pub fn enabled() -> bool {
    match ENABLED.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let on = std::env::var_os("HORIZON_HERD_MOVEMENT").is_some_and(|v| v == "1");
            ENABLED.store(if on { 2 } else { 1 }, Ordering::Relaxed);
            on
        }
    }
}

/// Turns herd movement on or off, over the environment.
pub fn set_enabled(on: bool) {
    ENABLED.store(if on { 2 } else { 1 }, Ordering::Relaxed);
}

/// Ticks between two looks at the herd, before the per-mob phase.
const PERIOD: i32 = 6;
/// Horizontal and vertical reach of the herd search, in blocks.
const VERTICAL: f64 = 6.0;
/// Speed modifier of a herd step: a calm walk.
const SPEED: f64 = 0.9;
/// A step stops being followed after this many ticks.
const MAX_TICKS: i32 = 100;
/// A step shorter than this (blocks) counts as calm: the member grazes instead.
const CALM_STEP: f64 = 4.0;
/// A calm follower grazes on one look in this many.
const DRIFT_EVERY: u64 = 3;
/// How far from the herd's centre a grazing spot may be, in blocks.
const DRIFT_RADIUS: f64 = 6.0;

fn params() -> SteeringParams {
    SteeringParams::GRAZING
}

fn registry() -> &'static (ProfileRegistry, NavigationProfileId) {
    static REGISTRY: OnceLock<(ProfileRegistry, NavigationProfileId)> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut builder = ProfileRegistry::builder();
        let profile = NavigationProfile::builder("horizon:herd_ground", EvaluatorKind::Ground)
            .build()
            .expect("the herd profile is valid");
        builder.register(profile).expect("one profile fits");
        let registry = builder.build();
        let id = registry
            .handle("horizon:herd_ground")
            .expect("just registered");
        (registry, id)
    })
}

/// The herd-following goal.
#[derive(Clone, Debug)]
pub struct HerdMovement {
    wait: i32,
    /// On whatever the switch says: set by tests, which must not flip the process-wide switch.
    forced: bool,
    target: Option<[f64; 3]>,
    ticks: i32,
    /// Looks taken so far: with the mob's id it picks the grazing spot, so no two mobs drift in step.
    epoch: u64,
}

impl HerdMovement {
    /// A goal whose first look is spread by the mob's id, so a herd does not all look on the same tick.
    pub fn new(mob_id: u32) -> Self {
        Self {
            wait: (mob_id % PERIOD as u32) as i32,
            forced: false,
            target: None,
            ticks: 0,
            epoch: 0,
        }
    }

    fn evaluate(&mut self, m: &Mob, cx: &Cx) -> Option<[f64; 3]> {
        let species = m.species();
        let pos = m.position;
        let reach = MAX_NEIGHBOR_RADIUS;
        let area = Aabb::new(
            Vec3::new(pos.x - reach, pos.y - VERTICAL, pos.z - reach),
            Vec3::new(pos.x + reach, pos.y + VERTICAL, pos.z + reach),
        );
        let herd: Vec<&Seen> =
            cx.w.others_near(area)
                .filter(|s| s.alive && !s.removed && s.species == species && !s.baby && !s.tame)
                .collect();
        if herd.is_empty() {
            return None;
        }
        // The leader is the lowest id; it keeps vanilla's behaviour.
        let leader = herd.iter().map(|s| s.id).min()?;
        if m.id < leader {
            return None;
        }
        let group = GroupKey(0);
        let mut grid = NeighborGrid::new();
        for s in &herd {
            grid.insert(
                u64::from(s.id),
                [s.position.x, s.position.y, s.position.z],
                group,
            );
        }
        let own = [pos.x, pos.y, pos.z];
        let found = grid.nearest(own, reach, group, Some(u64::from(m.id)));
        let states: Vec<NeighborState> = found
            .neighbors
            .iter()
            .filter_map(|n| {
                let s = herd.iter().find(|s| u64::from(s.id) == n.entity)?;
                Some(NeighborState {
                    neighbor: *n,
                    pos: [s.position.x, s.position.y, s.position.z],
                    velocity: [s.velocity.x, s.velocity.y, s.velocity.z],
                })
            })
            .collect();
        let leader_state = herd.iter().find(|s| s.id == leader).map(|s| LeaderState {
            pos: [s.position.x, s.position.y, s.position.z],
            velocity: [s.velocity.x, s.velocity.y, s.velocity.z],
        });
        self.epoch += 1;
        let step = match steer(
            &params(),
            own,
            [m.velocity.x, m.velocity.y, m.velocity.z],
            &states,
            leader_state,
        ) {
            Steering::Go { target } => Some(target),
            Steering::Settled => None,
            Steering::Detached => return None,
        };
        // A calm member (settled, or only a short way from where the herd wants it) grazes: one look in
        // `DRIFT_EVERY`, staggered by id, it wanders to a spot around the herd's centre instead of creeping or
        // standing in a knot. A member far from the herd keeps its steering step.
        let calm = step.is_none_or(|t| (t[0] - own[0]).hypot(t[2] - own[2]) < CALM_STEP);
        if !calm {
            return step;
        }
        if !(self.epoch + u64::from(m.id)).is_multiple_of(DRIFT_EVERY) {
            return None;
        }
        let n = states.len().max(1) as f64;
        let mut centre = [0.0_f64; 3];
        for s in &states {
            for (c, p) in centre.iter_mut().zip(s.pos) {
                *c += p / n;
            }
        }
        if states.is_empty() {
            centre = own;
        }
        Some(drift_target(
            u64::from(m.id),
            self.epoch,
            centre,
            DRIFT_RADIUS,
        ))
    }
}

impl Goal for HerdMovement {
    goal_clone!();
    fn flags(&self) -> u8 {
        MOVE
    }
    fn can_use(&mut self, m: &mut Mob, cx: &mut Cx) -> bool {
        if !(self.forced || enabled()) || m.extra.age < 0 || m.extra.tame || !m.alive() {
            return false;
        }
        self.wait -= 1;
        if self.wait > 0 {
            return false;
        }
        self.wait = PERIOD;
        self.target = self.evaluate(m, cx);
        self.target.is_some()
    }
    fn can_continue(&mut self, m: &mut Mob, _: &mut Cx) -> bool {
        (self.forced || enabled()) && self.ticks < MAX_TICKS && m.ai.nav.is_in_progress()
    }
    fn start(&mut self, m: &mut Mob, cx: &mut Cx) {
        self.ticks = 0;
        let Some(at) = self.target else { return };
        let (registry, profile) = registry();
        let intent = NavigationIntent::to_position(*profile, at, SPEED);
        let mut service = VanillaNavigation::new(m, cx.w, registry);
        service.navigate(&intent);
    }
    fn stop(&mut self, m: &mut Mob, _: &mut Cx) {
        self.target = None;
        m.nav_stop();
    }
    fn tick(&mut self, _: &mut Mob, _: &mut Cx) {
        self.ticks += 1;
    }
}

/// How far an alarmed mob runs, in blocks.
const FLEE_DISTANCE: f64 = 10.0;
/// Speed modifier of a flight: faster than a walk, short of vanilla's own panic.
const FLEE_SPEED: f64 = 1.4;
/// A flight ends after this many ticks at most.
const FLEE_TICKS: i32 = 80;
/// Looks (one per `ALARM_PERIOD` goal checks) a mob ignores alarms for after a flight, so an alarm cannot ping-pong
/// through a herd for ever.
const REFRACTORY_LOOKS: i32 = 12;
/// Goal checks between two looks for a frightened neighbour.
const ALARM_PERIOD: i32 = 3;

/// A scare spreading through a herd: a mob that sees a panicking herd-mate runs away from it, and while it runs it is
/// itself panicking, so its own neighbours may catch the alarm in turn.
///
/// The rule is `horizon_navigation::AlarmGroup`'s, one mob at a time: a neighbour within `radius` that the mob can
/// see adds a dose that falls off with distance, and at the threshold the mob bolts, away from the source. Mobs tick
/// in parallel islands with no level-wide owner, so the engine evaluates the rule from each mob's own view (the
/// snapshot's `panicking` flag) instead of stepping one shared `AlarmGroup`. A mob is deaf to alarms for a while after
/// it stops running, which is what makes a stampede settle. Off with the rest of herd movement.
#[derive(Clone, Debug)]
pub struct HerdAlarm {
    wait: i32,
    forced: bool,
    target: Option<[f64; 3]>,
    ticks: i32,
    refractory: i32,
}

impl HerdAlarm {
    pub fn new(mob_id: u32) -> Self {
        Self {
            wait: (mob_id % ALARM_PERIOD as u32) as i32,
            forced: false,
            target: None,
            ticks: 0,
            refractory: 0,
        }
    }

    /// The point to run to, if the visible panicking herd-mates add up to an alarm.
    fn evaluate(&self, m: &Mob, cx: &Cx) -> Option<[f64; 3]> {
        let p = AlarmParams::HERD;
        let pos = m.position;
        let area = Aabb::new(
            Vec3::new(pos.x - p.radius, pos.y - VERTICAL, pos.z - p.radius),
            Vec3::new(pos.x + p.radius, pos.y + VERTICAL, pos.z + p.radius),
        );
        let eye = Vec3::new(pos.x, m.eye_y(), pos.z);
        let mut dose = 0.0;
        let mut away = [0.0_f64; 2];
        // Herd-mates arrive in the snapshot's order, which is the entity order, so the sums are reproducible.
        for s in cx.w.others_near(area) {
            if !(s.alive && !s.removed && s.species == m.species() && s.panicking) {
                continue;
            }
            let d = (pos.x - s.position.x).hypot(pos.z - s.position.z);
            if d > p.radius
                || !cx
                    .w
                    .line_of_sight(eye, Vec3::new(s.position.x, s.eye_y, s.position.z))
            {
                continue;
            }
            let share = p.transfer * (1.0 - d / p.radius);
            dose += share;
            away[0] += (pos.x - s.position.x) * share;
            away[1] += (pos.z - s.position.z) * share;
        }
        let len = away[0].hypot(away[1]);
        (dose >= p.threshold && len > 1e-9).then(|| {
            [
                pos.x + away[0] / len * FLEE_DISTANCE,
                pos.y,
                pos.z + away[1] / len * FLEE_DISTANCE,
            ]
        })
    }
}

impl Goal for HerdAlarm {
    goal_clone!();
    fn flags(&self) -> u8 {
        MOVE
    }
    fn can_use(&mut self, m: &mut Mob, cx: &mut Cx) -> bool {
        // A mob already panicking runs vanilla's own panic, and a tame one never joins a herd.
        if !(self.forced || enabled())
            || m.extra.age < 0
            || m.extra.tame
            || !m.alive()
            || m.ai.panicking
        {
            return false;
        }
        self.wait -= 1;
        if self.wait > 0 {
            return false;
        }
        self.wait = ALARM_PERIOD;
        if self.refractory > 0 {
            self.refractory -= 1;
            return false;
        }
        self.target = self.evaluate(m, cx);
        self.target.is_some()
    }
    fn can_continue(&mut self, m: &mut Mob, _: &mut Cx) -> bool {
        self.ticks < FLEE_TICKS && m.ai.nav.is_in_progress()
    }
    fn start(&mut self, m: &mut Mob, cx: &mut Cx) {
        self.ticks = 0;
        let Some(at) = self.target else { return };
        let (registry, profile) = registry();
        let intent = NavigationIntent::to_position(*profile, at, FLEE_SPEED);
        let mut service = VanillaNavigation::new(m, cx.w, registry);
        service.navigate(&intent);
        // Running mobs are what their neighbours see as panicking.
        m.ai.panicking = true;
    }
    fn stop(&mut self, m: &mut Mob, _: &mut Cx) {
        self.target = None;
        m.nav_stop();
        m.ai.panicking = false;
        self.refractory = REFRACTORY_LOOKS;
    }
    fn tick(&mut self, _: &mut Mob, _: &mut Cx) {
        self.ticks += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_client_lib::mobs::world::with_built_test_world;
    use std::sync::Arc;

    fn shelf(
        world: &mut horizon_client_lib::world::World,
        registry: &horizon_world::registry::BlockRegistry,
    ) {
        let grass = registry.default_state("minecraft:grass_block").unwrap();
        for cx in -3..3 {
            for cz in -3..3 {
                world.chunks.insert(
                    (cx, cz),
                    Arc::new(horizon_client_lib::chunk::Chunk::empty(cx, cz)),
                );
            }
        }
        for x in -16..=16 {
            for z in -16..=16 {
                world.set(x, 63, z, grass).unwrap();
            }
        }
    }

    /// The block a cow with id `id` at the origin walks to after its herd goal ran, with other cows (id, x, z) in
    /// the level; `forced` turns the goal on regardless of the switch. `None` without the vanilla data.
    fn walk(id: u32, others: &[(u32, f64, f64)], forced: bool) -> Option<Option<[i32; 3]>> {
        let mut kind = None;
        with_built_test_world(&[], shelf, |_, types| {
            kind = Some(Arc::new(types.types["minecraft:cow"].clone()));
        });
        let kind = kind?;
        let seen: Vec<Seen> = others
            .iter()
            .map(|&(i, x, z)| {
                Mob::new(i, kind.clone(), Vec3::new(x, 64.0, z), 0.0)
                    .seen(None, &horizon_client_lib::items::Items::empty())
            })
            .collect();
        let mut out = None;
        with_built_test_world(&seen, shelf, |w, _| {
            let mut m = Mob::new(id, kind.clone(), Vec3::new(0.5, 64.0, 0.5), 0.0);
            m.on_ground = true;
            let mut goal = HerdMovement::new(id);
            goal.forced = forced;
            goal.wait = 0;
            let mut damage = horizon_client_lib::health::TestLevel::new(0);
            let mut events = Vec::new();
            let mut cx = Cx {
                w,
                level: &mut damage.level(),
                events: &mut events,
            };
            if goal.can_use(&mut m, &mut cx) {
                goal.start(&mut m, &mut cx);
            }
            out = Some(m.ai.nav.target_pos);
        });
        out
    }

    #[test]
    fn a_follower_walks_towards_a_distant_leader() {
        let Some(target) = walk(5, &[(1, 12.5, 0.5)], true) else {
            return;
        };
        let target = target.expect("a follower sets off for the herd");
        assert!(target[0] >= 5, "it heads for the leader at +x: {target:?}");
    }

    #[test]
    fn the_leader_and_a_lone_cow_keep_vanilla_behaviour() {
        let Some(leader) = walk(1, &[(5, 12.5, 0.5)], true) else {
            return;
        };
        assert_eq!(leader, None, "the lowest id leads and does not follow");
        assert_eq!(walk(5, &[], true), Some(None), "no herd, no herd step");
    }

    #[test]
    fn a_calm_follower_grazes_around_the_herd_on_its_own_cadence() {
        // A leader two blocks away: the steering step is short, so the follower grazes rather than creeping.
        let mut kind = None;
        with_built_test_world(&[], shelf, |_, types| {
            kind = Some(Arc::new(types.types["minecraft:cow"].clone()));
        });
        let Some(kind) = kind else { return };
        let seen = vec![
            Mob::new(1, kind.clone(), Vec3::new(2.5, 64.0, 0.5), 0.0)
                .seen(None, &horizon_client_lib::items::Items::empty()),
        ];
        with_built_test_world(&seen, shelf, |w, _| {
            let mut m = Mob::new(5, kind.clone(), Vec3::new(0.5, 64.0, 0.5), 0.0);
            m.on_ground = true;
            let mut goal = HerdMovement::new(5);
            goal.forced = true;
            let mut damage = horizon_client_lib::health::TestLevel::new(0);
            let mut events = Vec::new();
            let mut cx = Cx {
                w,
                level: &mut damage.level(),
                events: &mut events,
            };
            let mut spots = Vec::new();
            let mut idle = 0;
            for _ in 0..12 {
                goal.wait = 0;
                if goal.can_use(&mut m, &mut cx) {
                    spots.push(goal.target.expect("a started goal has a target"));
                } else {
                    idle += 1;
                }
            }
            // One look in three grazes, and the rest stand still.
            assert_eq!(spots.len(), 4, "{spots:?}");
            assert_eq!(idle, 8);
            for s in &spots {
                let d = (s[0] - 2.5).hypot(s[2] - 0.5);
                assert!(
                    d <= DRIFT_RADIUS + 1e-9,
                    "a spot stays within the radius of the herd: {s:?}"
                );
            }
            assert!(
                spots.windows(2).all(|p| p[0] != p[1]),
                "each look picks another spot"
            );
        });
    }

    #[test]
    fn it_does_nothing_while_off() {
        // The process-wide switch is off by default, and a goal that is not forced reads it.
        assert!(!enabled());
        let Some(walked) = walk(5, &[(1, 12.5, 0.5)], false) else {
            return;
        };
        assert_eq!(walked, None);
    }

    /// The block a sheep with id 5 at (0.5, 64, 0.5) runs to when `others` (id, x, z, panicking) are around, and
    /// whether it then counts as panicking; `wall` puts a stone wall between it and anything at +x.
    fn flight(others: &[(u32, f64, f64, bool)], wall: bool) -> Option<(Option<[i32; 3]>, bool)> {
        let mut kind = None;
        with_built_test_world(&[], shelf, |_, types| {
            kind = Some(Arc::new(types.types["minecraft:sheep"].clone()));
        });
        let kind = kind?;
        let seen: Vec<Seen> = others
            .iter()
            .map(|&(i, x, z, panicking)| {
                let mut o = Mob::new(i, kind.clone(), Vec3::new(x, 64.0, z), 0.0);
                o.ai.panicking = panicking;
                o.seen(None, &horizon_client_lib::items::Items::empty())
            })
            .collect();
        let mut out = None;
        let build = move |world: &mut horizon_client_lib::world::World,
                          registry: &horizon_world::registry::BlockRegistry| {
            shelf(world, registry);
            if wall {
                let stone = registry.default_state("minecraft:stone").unwrap();
                for z in -4..=4 {
                    for y in 64..=68 {
                        world.set(3, y, z, stone).unwrap();
                    }
                }
            }
        };
        with_built_test_world(&seen, build, |w, _| {
            let mut m = Mob::new(5, kind.clone(), Vec3::new(0.5, 64.0, 0.5), 0.0);
            m.on_ground = true;
            let mut goal = HerdAlarm::new(5);
            goal.forced = true;
            goal.wait = 0;
            let mut damage = horizon_client_lib::health::TestLevel::new(0);
            let mut events = Vec::new();
            let mut cx = Cx {
                w,
                level: &mut damage.level(),
                events: &mut events,
            };
            if goal.can_use(&mut m, &mut cx) {
                goal.start(&mut m, &mut cx);
            }
            out = Some((m.ai.nav.target_pos, m.ai.panicking));
        });
        out
    }

    #[test]
    fn a_visible_panicking_neighbour_makes_a_mob_bolt_away_from_it() {
        let Some((target, panicking)) = flight(&[(9, 5.5, 0.5, true)], false) else {
            return;
        };
        let target = target.expect("it runs");
        assert!(target[0] < 0, "away from the scare at +x: {target:?}");
        assert!(
            panicking,
            "a running mob is what its neighbours see as panicking"
        );
    }

    #[test]
    fn calm_far_or_hidden_neighbours_cause_no_alarm() {
        let Some(calm) = flight(&[(9, 5.5, 0.5, false)], false) else {
            return;
        };
        assert_eq!(calm, (None, false), "not panicking");
        let Some(far) = flight(&[(9, 30.5, 0.5, true)], false) else {
            return;
        };
        assert_eq!(far, (None, false), "beyond twelve blocks");
        let Some(hidden) = flight(&[(9, 6.5, 0.5, true)], true) else {
            return;
        };
        assert_eq!(hidden, (None, false), "behind a wall");
    }

    #[test]
    fn a_mob_deaf_after_its_flight_ignores_a_new_alarm() {
        let mut kind = None;
        with_built_test_world(&[], shelf, |_, types| {
            kind = Some(Arc::new(types.types["minecraft:sheep"].clone()));
        });
        let Some(kind) = kind else { return };
        let mut o = Mob::new(9, kind.clone(), Vec3::new(5.5, 64.0, 0.5), 0.0);
        o.ai.panicking = true;
        let seen = vec![o.seen(None, &horizon_client_lib::items::Items::empty())];
        with_built_test_world(&seen, shelf, |w, _| {
            let mut m = Mob::new(5, kind.clone(), Vec3::new(0.5, 64.0, 0.5), 0.0);
            m.on_ground = true;
            let mut goal = HerdAlarm::new(5);
            goal.forced = true;
            goal.refractory = REFRACTORY_LOOKS;
            let mut damage = horizon_client_lib::health::TestLevel::new(0);
            let mut events = Vec::new();
            let mut cx = Cx {
                w,
                level: &mut damage.level(),
                events: &mut events,
            };
            let mut ran = 0;
            for _ in 0..REFRACTORY_LOOKS {
                goal.wait = 0;
                if goal.can_use(&mut m, &mut cx) {
                    ran += 1;
                }
            }
            assert_eq!(ran, 0, "still deaf for the refractory looks");
            goal.wait = 0;
            assert!(
                goal.can_use(&mut m, &mut cx),
                "and alarmed once they are over"
            );
        });
    }
}
